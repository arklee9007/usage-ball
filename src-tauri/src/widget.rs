use crate::store::{self, Bucket, Remote};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::{fs, path::PathBuf};

fn provider_from_remote(c: &Connection, agent: &str, active: Option<Remote>) -> Value {
    let Some(r) = active else { return json!({"state":"unavailable","account":null,"updatedAt":null,"short":null,"weekly":null}); };
    let Some(id) = r.identity else { return json!({"state":r.state,"account":null,"updatedAt":null,"short":null,"weekly":null}); };
    let cached: Option<(i64, Vec<Bucket>)> = store::get(c, &format!("quota/{agent}/{}", id.key));
    let (updated, buckets) = cached.unwrap_or((0, vec![]));
    let bucket = if agent == "agy" { buckets.iter().find(|b| b.name == "Gemini Models").or_else(|| buckets.first()) } else { buckets.first() };
    json!({"state":r.state,"account":id.label,"updatedAt":if updated > 0 {Some(updated)} else {None},
        "short":bucket.map(|b| &b.short),"weekly":bucket.map(|b| &b.weekly)})
}

fn provider(c: &Connection, agent: &str) -> Value {
    let mut base = provider_from_remote(c, agent, store::get(c, &format!("active/{agent}")));
    if agent == "agy" {
        if let Some(obj) = base.as_object_mut() {
            obj.insert(
                "profiles".into(),
                json!({
                    "terminal": provider_from_remote(c, "agy", store::get(c, "active/agy/terminal")),
                    "desktop": provider_from_remote(c, "agy", store::get(c, "active/agy/desktop")),
                }),
            );
        }
    }
    base
}

pub fn export(c: &Connection) -> store::Result<()> {
    let root = PathBuf::from(std::env::var_os("USERPROFILE").ok_or("USERPROFILE unavailable")?).join("iCloudDrive");
    if !root.is_dir() { return Err("iCloud Drive root missing".into()); }
    let dir = root.join("AgentWidget");
    fs::create_dir_all(&dir)?;
    let prefs: store::Settings = store::get(c, "settings").unwrap_or_default();
    let data = json!({"version":1,"exportedAt":chrono::Utc::now().timestamp(),
        "staleAfterSeconds":prefs.sync_minutes.clamp(1,1440)*120,
        "providers":{"codex":provider(c,"codex"),"agy":provider(c,"agy"),
          "claude":{"state":"unsupported","loggedIn":false,"account":null,"updatedAt":null,"short":null,"weekly":null}}});
    let mut temp = tempfile::NamedTempFile::new_in(&dir)?;
    serde_json::to_writer_pretty(&mut temp, &data)?;
    temp.as_file().sync_all()?;
    temp.persist(dir.join("agent-usage.json"))?;
    Ok(())
}
