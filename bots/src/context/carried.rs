//! Receipts for sends that can still be withdrawn by a live provider. The
//! session record on disk contains the resulting keys, never the send list.
use super::*;
use std::collections::{BTreeSet, VecDeque};

#[derive(Default)]
pub(super) struct Sent {
    pub id: i64,
    pub keys: BTreeSet<&'static str>,
    pub topics: BTreeSet<String>,
}

#[derive(Default)]
pub(super) struct History(VecDeque<Sent>);
impl History {
    pub fn put(&mut self, mut sent: Sent) {
        if let Some(last) = self.0.back_mut()
            && last.id == sent.id
        {
            last.keys.append(&mut sent.keys);
            last.topics.append(&mut sent.topics);
        } else {
            self.0.push_back(sent);
            if self.0.len() > 32 {
                self.0.pop_front();
            }
        }
    }
    pub fn compact(&mut self) {
        self.0.retain_mut(|s| {
            s.keys.retain(|k| *k == "rules");
            s.topics.clear();
            !s.keys.is_empty()
        });
    }
    fn withdraw(&mut self, id: i64, keys: &mut V) -> bool {
        let Some(pos) = self.0.iter().position(|s| s.id == id) else {
            return false;
        };
        let sent = self.0.remove(pos).unwrap();
        for key in sent.keys {
            // Memory and topic deltas depend on their predecessors. A newer
            // replacement for rules, skills or a whole list stands by itself.
            match key {
                "firstRun" => keys[key] = json!(self.0.iter().any(|s| s.keys.contains(key))),
                "turns" => keys[key] = json!((keys.n(key) - 1).max(0)),
                "idle" => keys[key] = json!({}),
                "memory" => keys[key] = V::Null,
                _ if !self.0.iter().skip(pos).any(|s| s.keys.contains(key)) => keys[key] = V::Null,
                _ => (),
            }
        }
        for name in sent.topics {
            keys["topics"][&name] = json!("?")
        }
        true
    }
}
impl Plan {
    pub(super) fn carry(&mut self, id: i64) {
        self.sent.id = id;
        self.cache.history.put(std::mem::take(&mut self.sent));
    }
    /// Use only after an explicit refusal to run. A lost connection must
    /// instead leave pending set so that the whole input is reconsidered.
    pub fn refused(mut self, db: &Store, c: &V, id: i64) -> Result<()> {
        self.carry(id);
        let mut before = self.previous;
        // Account for the provisional person turn without consuming a slot
        // when no request was processed.
        before["turns"] = self.keys["turns"].clone();
        self.cache.history.withdraw(id, &mut before);
        db.exec("UPDATE turn_context SET receipt=?,pending=0 WHERE chat=? AND generation=? AND pending=1",
           params![before,c["id"],self.cache.generation])?;
        Ok(())
    }
}

#[test]
fn cancel_latest_and_withdraw_older() {
    let mut h = History::default();
    let remember = |h: &mut History, id, k| {
        h.put(Sent {
            id,
            keys: BTreeSet::from([k]),
            ..Sent::default()
        })
    };
    for i in 1..=33 {
        remember(&mut h, i, "soul")
    }
    remember(&mut h, 33, "rules");
    h.put(Sent {
        id: 34,
        keys: BTreeSet::from(["memory", "active", "skills", "idle", "firstRun"]),
        topics: BTreeSet::from(["ledger.md".into()]),
    });
    h.put(Sent {
        id: 35,
        keys: BTreeSet::from(["memory", "active", "skills"]),
        ..Sent::default()
    });
    assert_eq!(h.0.len(), 32);
    let mut keys = json!({"soul":"s","memory":"m","rules":"r","firstRun":true,
        "active":"a","skills":"l","idle":{"1":2},"topics":{"ledger.md":"1","other.md":"2"}});
    assert!(!h.withdraw(3, &mut keys));
    assert!(h.withdraw(4, &mut keys));
    assert_eq!(keys["soul"], "s");
    assert!(h.withdraw(34, &mut keys));
    assert_eq!(keys["topics"], json!({"ledger.md":"?","other.md":"2"}));
    assert!(keys["memory"].is_null());
    assert_eq!(keys["skills"], "l");
    assert_eq!(keys["active"], "a");
    assert_eq!(keys["firstRun"], false);
    assert_eq!(keys["idle"], json!({}));
    assert!(!h.withdraw(34, &mut keys));
    h.compact();
    assert_eq!(h.0.len(), 1);
    assert!(h.withdraw(33, &mut keys));
    assert!(keys["rules"].is_null());
    assert_eq!(keys["soul"], "s");
}
