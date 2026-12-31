//! Secret values outside bot profiles. The vault and the corresponding
//! configuration reference commit or roll back in the same SQLite transaction.
use super::*;

#[cfg(all(not(test), windows))]
mod os {
    use super::*;
    use base64::{Engine, engine::general_purpose::STANDARD};
    use std::{
        ffi::c_void,
        ptr::{null, null_mut},
    };
    #[repr(C)]
    struct Blob {
        size: u32,
        bytes: *mut u8,
    }
    #[link(name = "crypt32")]
    unsafe extern "system" {
        fn CryptProtectData(
            data: *const Blob,
            description: *const u16,
            entropy: *const Blob,
            reserved: *mut c_void,
            prompt: *mut c_void,
            flags: u32,
            out: *mut Blob,
        ) -> i32;
        fn CryptUnprotectData(
            data: *const Blob,
            description: *mut *mut u16,
            entropy: *const Blob,
            reserved: *mut c_void,
            prompt: *mut c_void,
            flags: u32,
            out: *mut Blob,
        ) -> i32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LocalFree(memory: *mut c_void) -> *mut c_void;
    }

    fn protect(input: &[u8], encrypt: bool) -> Result<Vec<u8>> {
        ensure!(!input.is_empty(), "資格情報が空です");
        let data = Blob {
            size: input.len().try_into()?,
            bytes: input.as_ptr().cast_mut(),
        };
        let mut out = Blob {
            size: 0,
            bytes: null_mut(),
        };
        // User scope, CRYPTPROTECT_UI_FORBIDDEN. DPAPI owns the returned buffer.
        unsafe {
            let ok = if encrypt {
                CryptProtectData(&data, null(), null(), null_mut(), null_mut(), 1, &mut out)
            } else {
                CryptUnprotectData(
                    &data,
                    null_mut(),
                    null(),
                    null_mut(),
                    null_mut(),
                    1,
                    &mut out,
                )
            };
            ensure!(
                ok != 0 && !out.bytes.is_null(),
                "Windows で資格情報を保護できません"
            );
            let bytes = std::slice::from_raw_parts(out.bytes, out.size as usize).to_vec();
            LocalFree(out.bytes.cast());
            Ok(bytes)
        }
    }
    pub fn seal(value: &str) -> Result<String> {
        Ok(STANDARD.encode(protect(value.as_bytes(), true)?))
    }
    pub fn open(value: &str) -> Result<String> {
        Ok(String::from_utf8(protect(
            &STANDARD.decode(value)?,
            false,
        )?)?)
    }
}

#[cfg(all(not(test), not(windows)))]
mod os {
    use super::*;
    // A background process must never start an unlock dialog or fall back to plaintext.
    pub fn seal(_: &str) -> Result<String> {
        bail!("この実行先では OS の鍵保管庫を利用できないため、ヘッダーを保存できません")
    }
    pub fn open(_: &str) -> Result<String> {
        bail!("この実行先では保存済みヘッダーを開けません")
    }
}

#[cfg(test)]
mod os {
    use super::*;
    use std::{
        collections::BTreeMap,
        sync::{LazyLock, Mutex},
    };
    static VAULT: LazyLock<Mutex<BTreeMap<String, String>>> = LazyLock::new(Default::default);
    pub fn seal(value: &str) -> Result<String> {
        let id = uid();
        VAULT.lock().unwrap().insert(id.clone(), value.to_owned());
        Ok(id)
    }
    pub fn open(id: &str) -> Result<String> {
        VAULT
            .lock()
            .unwrap()
            .get(id)
            .cloned()
            .context("テスト用資格情報がありません")
    }
}

fn namespace(bot: &V) -> String {
    format!(
        "bot-tool-credentials/{}/",
        hash(&json!([bot["home"], bot["id"]]).to_string())
    )
}
pub(super) fn forget(db: &Store, bot: &V) -> Result<()> {
    ensure!(!db.conn.is_autocommit(), "削除範囲を確認してください");
    db.exec(
        "DELETE FROM settings WHERE substr(name,1,length(?1))=?1",
        [namespace(bot)],
    )?;
    Ok(())
}

fn key(bot: &V, id: &str) -> Result<String> {
    ensure!(
        id.len() == 32 && id.bytes().all(|c| c.is_ascii_hexdigit()),
        "資格情報の参照を確認してください"
    );
    Ok(format!("{}{id}", namespace(bot)))
}

fn value(db: &Store, bot: &V, id: &str) -> Result<String> {
    let entry = db.one("SELECT value FROM settings WHERE name=?", [key(bot, id)?])?;
    Ok(entry.s("value").to_owned())
}

pub(super) fn version(db: &Store, bot: &V, servers: &V) -> Result<String> {
    let mut fingerprints = vec![];
    for server in servers
        .as_object()
        .context("MCP の設定を確認してください")?
        .values()
    {
        if let Some(id) = server["credential"].as_str() {
            fingerprints.push((id, value(db, bot, id).ok().map(|data| hash(&data))));
        }
    }
    Ok(hash(
        &json!([bot["id"], bot["home"], bot["tools"], fingerprints]).to_string(),
    ))
}

pub(super) fn read(db: &Store, bot: &V, server: &V) -> Result<V> {
    let Some(id) = server["credential"].as_str() else {
        return Ok(server.clone());
    };
    let entry: V = serde_json::from_str(&os::open(&value(db, bot, id)?)?)?;
    ensure!(
        entry["folder"] == bot["home"]
            && entry["bot"] == bot["id"]
            && entry["id"] == id
            && entry["url"] == server["url"]
            && entry["headers"].is_object(),
        "資格情報の保存先が違います"
    );
    let mut expanded = server.clone();
    expanded.as_object_mut().unwrap().remove("credential");
    expanded["headers"] = entry["headers"].clone();
    Ok(expanded)
}

pub(super) fn save(db: &Store, bot: &V, previous: &V, server: &mut V) -> Result<()> {
    if !server["headers"]
        .as_object()
        .is_some_and(|headers| !headers.is_empty())
    {
        return Ok(());
    }
    ensure!(!db.conn.is_autocommit(), "設定の保存処理を確認してください");
    let id = previous["credential"]
        .as_str()
        .filter(|_| previous["url"] == server["url"])
        .map_or_else(uid, String::from);
    let data = os::seal(
        &json!({"folder":bot["home"],"bot":bot["id"],"id":id,"url":server["url"],
        "headers":server["headers"]})
        .to_string(),
    )?;
    db.exec(
        "INSERT OR REPLACE INTO settings(name,value) VALUES(?,?)",
        params![key(bot, &id)?, data],
    )?;
    let obj = server.as_object_mut().unwrap();
    let headers = obj.remove("headers").unwrap();
    obj.insert(
        "headerNames".into(),
        json!(headers.as_object().unwrap().keys().collect::<Vec<_>>()),
    );
    obj.insert("credential".into(), json!(id));
    Ok(())
}

pub(super) fn discard(db: &Store, bot: &V, old: &V, new: &V) -> Result<()> {
    if let Some(id) = old["credential"].as_str()
        && new["credential"] != id
    {
        ensure!(!db.conn.is_autocommit(), "設定の削除処理を確認してください");
        db.exec("DELETE FROM settings WHERE name=?", [key(bot, id)?])?;
    }
    Ok(())
}
