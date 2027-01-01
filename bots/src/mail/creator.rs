//! A helper sends as the conversation that started the chain. Only records
//! written by this store are evidence. Never accept an identity from send args.
use super::*;

const MAX_CREATOR_HOPS: usize = 8;

fn facts(d:&V)->V {
    serde_json::from_str(d.s("start_facts")).unwrap_or_default()
}

pub(crate) fn source(db:&Store,worker:&V)->Result<V> {
    if !worker["id"].is_i64() || !worker["ended"].is_null() ||
        !matches!(worker.s("state"),"running"|"waiting") {
        return Ok(V::Null);
    }
    let mut row=worker.clone();
    for _ in 0..MAX_CREATOR_HOPS {
        let Some(previous)=facts(&row)["creatorDispatchId"].as_i64() else {break;};
        let Some(parent)=db.rows("SELECT d.*,i.run FROM dispatches d JOIN items i ON i.id=d.item
            WHERE d.id=? AND d.worker=? AND i.run IS ?", params![previous,row["parent"],row["run"]])?
            .pop() else {break;};
        row=parent;
    }
    let origin=db.rows("SELECT id,bot,room FROM chats WHERE id=?",params![row["parent"]])?
        .pop().unwrap_or_default();
    Ok(json!({"session":row["parent"],"bot":origin["bot"],"room":origin["room"],
        "dispatch":worker["id"],"terminal":row["parent"].is_null() && facts(&row)["terminalCreated"]==true}))
}

pub(crate) fn own_chat(origin:&V,received:&V,via_alias:bool)->bool {
    !via_alias && origin["session"].is_string() && origin["bot"].is_string()
        && origin["session"]==received["id"] && origin["bot"]==received["bot"]
}

fn add(people:&mut Vec<V>,one:&V) {
    let mut normalized=match one.s("kind") {
        "owner"=>json!("owner"),
        "unknown" if !one.yes("notOwner")=>json!("unknown"),
        "unknown"|"person"=>one.clone(),
        _ if one=="owner"||one=="unknown"=>one.clone(),
        _=>json!("unknown"),
    };
    if normalized["kind"]=="person" {
        if let Some(existing)=people.iter_mut().find(|v|v["kind"]=="person" &&
            ["source","userId","workspaceId","role"].iter().all(|key|v[*key]==normalized[*key])) {
            for flag in ["asked","relayed"] {
                if normalized.yes(flag) {existing[flag]=json!(true);}
            }
            return;
        }
        if normalized.s("source").is_empty() || normalized.s("userId").is_empty() {
            normalized=json!("unknown");
        }
    }
    if !people.contains(&normalized) {people.push(normalized);}
}

// A shared account must already have been resolved by the receiving host.
// Pod's local turn has no such account and passes None.
pub(crate) fn carried(turn:&V,askers:&[V],is_for:&[V],teammate:Option<&V>)->V {
    let known=turn["askers"].as_array().map(Vec::as_slice).unwrap_or_default();
    let combine=|initial:&V,extra:&[V]|{
        let mut joined=vec![];
        for one in initial.as_array().map(Vec::as_slice).unwrap_or(known).iter().chain(extra) {
            let owner=one=="owner" || one["kind"]=="owner";
            add(&mut joined,if owner {teammate.unwrap_or(one)} else {one});
        }
        joined
    };
    let mut asked=turn["isFor"]["asked"].as_array().cloned().unwrap_or_default();
    for one in is_for {
        if one=="owner" || one["kind"]=="owner" {
            if let Some(person)=teammate {
                if person.yes("asked") {
                    let mut named=person.clone();
                    named.as_object_mut().unwrap().remove("asked");
                    asked.push(named);
                }
            } else {asked.push(json!("owner"));}
        } else if one["kind"]=="person" && one.yes("asked") {
            let mut named=one.clone();
            named.as_object_mut().unwrap().remove("asked");
            asked.push(named);
        }
    }
    json!({"askers":combine(&turn["askers"],askers),
        "askedBy":combine(&turn["askedBy"],askers),
        "isFor":{"people":combine(&turn["isFor"]["people"],if is_for.is_empty(){askers}else{is_for}),"asked":asked}})
}

pub(crate) fn continuation(original:&V)->V {
    match facts(original).get("actsFor") {
        None|Some(V::Null)=>json!(["owner"]),
        Some(V::Array(people)) if !people.is_empty()=>json!(people),
        _=>json!(["unknown"]),
    }
}

fn turn_people(db:&Store,turn:&V,owner_call:bool)->Result<V> {
    let mut people=vec![];
    let rows=db.rows("SELECT m.id,m.card,m.role,m.source,m.purpose,r.requesters
        FROM messages m LEFT JOIN mail_requests r ON r.message=m.id
        WHERE m.id=?1 OR m.id IN (SELECT message FROM turn_inputs WHERE opener=?1)
        OR m.id IN (SELECT parent FROM request_children l JOIN messages a ON a.reply_to=l.child
            WHERE a.id=?1) ORDER BY m.id", params![turn["id"]])?;
    for row in rows {
        if let Ok(prior)=serde_json::from_str::<Vec<V>>(row.s("requesters")) {
            for person in prior {add(&mut people,&person);}
        } else if matches!(row.s("purpose"),"remote"|"github"|"remote-mail"|"worker")
            || matches!(row.s("role"),"owner"|"copy") && row["source"].is_string() {
            add(&mut people,&json!("unknown"));
        } else if context::input::personal(&row) {
            add(&mut people,&json!("owner"));
        }
    }
    if people.is_empty() {
        people.push(json!(if owner_call && turn.is_null() {"owner"} else {"unknown"}));
    }
    Ok(json!(people))
}

pub(crate) fn turn(db:&Store,id:&V)->Result<V> {
    Ok(db.rows("SELECT id,root,role,purpose,source,card FROM messages WHERE chat=?
        AND delivery='running' ORDER BY id LIMIT 1",params![id])?.pop().unwrap_or_default())
}

pub(crate) fn people(db:&Store,origin:&V,worker:&V,opening:&V,owner_call:bool)->Result<V> {
    if worker["id"].is_i64() {
        if origin.is_null() || db.has("SELECT 1 FROM peer_receipts WHERE dispatch=?",params![worker["id"]])? {
            return Ok(json!(["unknown"]));
        }
        if !origin["bot"].is_string() {
            return Ok(json!([if origin["session"].is_string() || origin.yes("terminal") {"owner"}else{"unknown"}]));
        }
        let saved=facts(worker);
        if let Some(stamp)=saved.get("actsFor") {
            return Ok(if stamp.as_array().is_some_and(|s|!s.is_empty()) {stamp.clone()}else{json!(["unknown"])});
        }
        return turn_people(db,opening,true);
    }
    turn_people(db,opening,owner_call)
}

pub(crate) fn for_start(db:&Store,parent:&V,creator:&V)->Result<V> {
    if creator.is_i64() {
        let d=db.one("SELECT d.*,i.run FROM dispatches d JOIN items i ON i.id=d.item
            WHERE d.id=? AND d.worker=?",params![creator,parent["id"]])?;
        let origin=source(db,&d)?;
        let opening=turn(db,&origin["session"])?;
        return people(db,&origin,&d,&opening,false);
    }
    turn_people(db,&turn(db,&parent["id"])?,true)
}
