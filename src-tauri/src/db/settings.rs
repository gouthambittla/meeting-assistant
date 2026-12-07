use super::Db;
use crate::error::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use specta::Type;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ThemePref {
    System,
    Dark,
    Light,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub reminder_minutes: u8,
    pub start_with_windows: bool,
    pub theme: ThemePref,
    pub claude_model: String,
    pub ms_client_id: Option<String>,
    pub ms_tenant: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            reminder_minutes: 10,
            start_with_windows: false,
            theme: ThemePref::System,
            claude_model: "claude-opus-5-5".into(),
            ms_client_id: None,
            ms_tenant: "organizations".into(),
        }
    }
}

fn is_guid(s: &str) -> bool {
    let parts: Vec<&str> = s.split('-').collect();
    let lens = [8, 4, 4, 4, 12];
    parts.len() == 5
        && parts
            .iter()
            .zip(lens)
            .all(|(p, n)| p.len() == n && p.chars().all(|c| c.is_ascii_hexdigit()))
}

impl Settings {
    pub fn validate(&self) -> AppResult<()> {
        if self.reminder_minutes > 60 {
            return Err(AppError::InvalidInput(
                "Reminder must be between 0 and 60 minutes".into(),
            ));
        }
        if self.claude_model.trim().is_empty() {
            return Err(AppError::InvalidInput(
                "Claude model must not be blank".into(),
            ));
        }
        if self.ms_tenant.trim().is_empty() {
            return Err(AppError::InvalidInput("Tenant must not be blank".into()));
        }
        if let Some(id) = &self.ms_client_id
            && !is_guid(id)
        {
            return Err(AppError::InvalidInput(
                "Microsoft client ID must be a GUID".into(),
            ));
        }
        Ok(())
    }
}

pub struct SettingsRepo<'a>(pub &'a Db);

impl SettingsRepo<'_> {
    pub fn load(&self) -> AppResult<Settings> {
        let rows: Vec<(String, String)> = self.0.with_conn(|c| {
            let mut st = c.prepare("SELECT key, value FROM settings")?;
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect()
        })?;
        // Start from defaults serialized as a JSON object, then overlay stored
        // fields one at a time. A stored value that no longer parses or
        // validates keeps its default instead of failing the whole load.
        let mut obj = match serde_json::to_value(Settings::default())
            .map_err(|e| AppError::Db(e.to_string()))?
        {
            Value::Object(m) => m,
            _ => unreachable!("Settings serializes to an object"),
        };
        let valid = |o: &serde_json::Map<String, Value>| {
            serde_json::from_value::<Settings>(Value::Object(o.clone()))
                .is_ok_and(|s| s.validate().is_ok())
        };
        for (k, v) in rows {
            if !obj.contains_key(&k) {
                continue;
            }
            let Ok(val) = serde_json::from_str::<Value>(&v) else {
                continue;
            };
            if let Some(old) = obj.insert(k.clone(), val)
                && !valid(&obj)
            {
                obj.insert(k, old);
            }
        }
        serde_json::from_value(Value::Object(obj)).map_err(|e| AppError::Db(e.to_string()))
    }

    pub fn save(&self, s: &Settings) -> AppResult<()> {
        s.validate()?;
        let obj = match serde_json::to_value(s).map_err(|e| AppError::Db(e.to_string()))? {
            Value::Object(m) => m,
            _ => unreachable!("Settings serializes to an object"),
        };
        self.0.with_conn(|c| {
            for (k, v) in &obj {
                c.execute(
                    "INSERT INTO settings (key, value) VALUES (?1, ?2) \
                     ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                    (k, v.to_string()),
                )?;
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Db {
        Db::open_in_memory().unwrap()
    }

    #[test]
    fn defaults_when_empty() {
        let db = db();
        assert_eq!(SettingsRepo(&db).load().unwrap(), Settings::default());
    }

    #[test]
    fn save_and_load_roundtrip() {
        let db = db();
        let s = Settings {
            reminder_minutes: 5,
            start_with_windows: true,
            theme: ThemePref::Dark,
            claude_model: "claude-test".into(),
            ms_client_id: Some("00000000-0000-0000-0000-000000000000".into()),
            ms_tenant: "contoso.com".into(),
        };
        let repo = SettingsRepo(&db);
        repo.save(&s).unwrap();
        assert_eq!(repo.load().unwrap(), s);
        // Clearing an optional value persists too.
        let cleared = Settings {
            ms_client_id: None,
            ..s
        };
        repo.save(&cleared).unwrap();
        assert_eq!(repo.load().unwrap(), cleared);
    }

    #[test]
    fn invalid_stored_values_fall_back_per_field() {
        let db = db();
        let rows = [
            ("reminderMinutes", "\"ten\""),   // wrong JSON type
            ("theme", "\"purple\""),          // unknown variant
            ("msTenant", "\"\""),             // fails validation
            ("msClientId", "\"not-a-guid\""), // fails validation
            ("claudeModel", "\"claude-kept\""),
            ("startWithWindows", "true"),
            ("staleKey", "42"), // no longer a setting
        ];
        db.with_conn(|c| {
            for (k, v) in rows {
                c.execute("INSERT INTO settings (key, value) VALUES (?1, ?2)", (k, v))?;
            }
            Ok(())
        })
        .unwrap();
        assert_eq!(
            SettingsRepo(&db).load().unwrap(),
            Settings {
                claude_model: "claude-kept".into(),
                start_with_windows: true,
                ..Settings::default()
            }
        );
    }

    #[test]
    fn rejects_reminder_over_60() {
        let db = db();
        let s = Settings {
            reminder_minutes: 61,
            ..Settings::default()
        };
        assert!(matches!(
            SettingsRepo(&db).save(&s),
            Err(AppError::InvalidInput(_))
        ));
    }

    #[test]
    fn rejects_non_guid_client_id() {
        let db = db();
        let bad = Settings {
            ms_client_id: Some("abc".into()),
            ..Settings::default()
        };
        assert!(matches!(
            SettingsRepo(&db).save(&bad),
            Err(AppError::InvalidInput(_))
        ));
        let ok = Settings {
            ms_client_id: Some("00000000-0000-0000-0000-000000000000".into()),
            ..Settings::default()
        };
        assert!(SettingsRepo(&db).save(&ok).is_ok());
    }

    #[test]
    fn rejects_blank_model() {
        let db = db();
        let s = Settings {
            claude_model: "  ".into(),
            ..Settings::default()
        };
        assert!(matches!(
            SettingsRepo(&db).save(&s),
            Err(AppError::InvalidInput(_))
        ));
    }
}
