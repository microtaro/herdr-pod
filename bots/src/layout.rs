//! Deployment helpers. The original Windows layout is only ever read.
use super::*;
pub fn with_bots(mut layout: V) -> Result<V> {
    let list = layout["children"]
        .as_array_mut()
        .and_then(|a| a.iter_mut().find(|c| c["id"] == "sidebar"))
        .and_then(|s| s["children"].as_array_mut())
        .and_then(|a| a.iter_mut().find(|c| c["id"] == "sidebar-lists"))
        .context("この版のサイドバーと互換性がありません。Bots タブを利用できます")?;
    ensure!(
        list["type"] == "column"
            && list["children"]
                .as_array()
                .is_some_and(|a| a.iter().all(|v| v["id"] != "bots-list")),
        "未対応のレイアウトです"
    );
    let mut original = list.clone();
    original["id"] = json!("herdr-lists");
    original["size"] = json!({"weight":5});
    original["min"] = json!(150);
    list["children"] = json!([{"id":"bots-list","type":"block","size":{"weight":6},"min":160,"content":{"mod":"bots","props":{"rail":true}}},original]);
    let buttons: serde_json::Map<String, V> =
        serde_json::from_str(include_str!("../../mods/bots/sidebar-options.json"))?;
    if layout["options"].is_null() {
        layout["options"] = json!({});
    }
    let options = layout["options"]
        .as_object_mut()
        .context("レイアウトの options を確認してください")?;
    for (key, value) in buttons {
        options.entry(key).or_insert(value);
    }
    Ok(layout)
}
pub fn config() -> Result<()> {
    let exe = env::current_exe()?;
    println!(
        "export const cli = {};\nexport const prefix = [];",
        serde_json::to_string(&exe)?
    );
    Ok(())
}
