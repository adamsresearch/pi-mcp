use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::http::HeaderMap;
use dashmap::DashMap;
use rusqlite::{params, OptionalExtension};
use tracing::debug;

const SESSION_TTL: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Debug, Clone)]
struct Session {
    user_id: i64,
    created_at: Instant,
}

use remote_pi_device::{DeviceManager, PowerAction};

use crate::auth::{bearer_token_from_headers, session_token_from_headers, verify_secret, AuthUser};
use crate::db::Db;
use crate::error::{AppError, AppResult};
use crate::models::{
    ApiKeyDto, DeviceDto, DeviceState, DiscoveredDeviceDto, ReservationDto, Tags, UserDto,
};

#[derive(Debug, Clone)]
struct UserRecord {
    id: i64,
    username: String,
    pw_hash: String,
    is_admin: bool,
}

#[derive(Debug, Clone)]
struct ApiKeyRecord {
    id: i64,
    user_id: i64,
    username: String,
    is_admin: bool,
    key_hash: String,
    key_prefix: String,
}

#[derive(Debug, Clone)]
pub struct DbDevice {
    pub id: i64,
    pub device_key: String,
    pub usb_serial: Option<String>,
    pub name: Option<String>,
    pub created: String,
    pub tags: Tags,
}

#[derive(Debug, Clone)]
pub struct Reconciliation {
    pub devices: Vec<DeviceDto>,
    pub discovered: Vec<DiscoveredDeviceDto>,
}

#[derive(Clone)]
pub struct AppState {
    pub db: Db,
    pub device_manager: DeviceManager,
    sessions: Arc<DashMap<String, Session>>,
    reservations: Arc<DashMap<i64, i64>>,
}

impl AppState {
    pub fn new(db: Db, device_manager: DeviceManager) -> Self {
        Self {
            db,
            device_manager,
            sessions: Arc::new(DashMap::new()),
            reservations: Arc::new(DashMap::new()),
        }
    }

    pub fn create_session(&self, token: String, user: AuthUser) {
        self.sessions.insert(
            token,
            Session {
                user_id: user.id,
                created_at: Instant::now(),
            },
        );
    }

    pub fn remove_session(&self, token: &str) {
        self.sessions.remove(token);
    }

    pub async fn session_user(&self, token: &str) -> Option<AuthUser> {
        let user_id = match self.sessions.get(token) {
            Some(entry) if entry.created_at.elapsed() <= SESSION_TTL => entry.user_id,
            Some(entry) => {
                drop(entry);
                self.sessions.remove(token);
                return None;
            }
            None => return None,
        };

        self.get_user(user_id)
            .await
            .ok()
            .flatten()
            .map(|user| AuthUser {
                id: user.id,
                username: user.username,
                is_admin: user.is_admin,
            })
            .or_else(|| {
                self.sessions.remove(token);
                None
            })
    }

    pub fn reservation_owner(&self, device_id: i64) -> Option<i64> {
        self.reservations
            .get(&device_id)
            .map(|entry| *entry.value())
    }

    pub fn try_reserve(&self, device_id: i64, user_id: i64) -> AppResult<()> {
        match self.reservations.entry(device_id) {
            dashmap::mapref::entry::Entry::Occupied(_) => {
                Err(AppError::Conflict("device is already reserved".to_string()))
            }
            dashmap::mapref::entry::Entry::Vacant(entry) => {
                entry.insert(user_id);
                Ok(())
            }
        }
    }

    pub fn release_reservation(&self, device_id: i64, user_id: i64) -> AppResult<()> {
        match self.reservations.get(&device_id) {
            Some(owner) if *owner == user_id => {
                drop(owner);
                self.reservations.remove(&device_id);
                Ok(())
            }
            Some(_) => Err(AppError::Forbidden),
            None => Err(AppError::NotFound("reservation".to_string())),
        }
    }

    pub async fn authenticate_headers(&self, headers: &HeaderMap) -> AppResult<Option<AuthUser>> {
        if let Some(token) = session_token_from_headers(headers) {
            if let Some(user) = self.session_user(&token).await {
                return Ok(Some(user));
            }
        }

        if let Some(token) = bearer_token_from_headers(headers) {
            return self.authenticate_api_key(&token).await;
        }

        Ok(None)
    }

    pub async fn authenticate_with_query_or_headers(
        &self,
        headers: &HeaderMap,
        query_token: Option<&str>,
    ) -> AppResult<Option<AuthUser>> {
        if let Some(token) = query_token {
            return self.authenticate_api_key(token).await;
        }
        self.authenticate_headers(headers).await
    }

    async fn authenticate_api_key(&self, token: &str) -> AppResult<Option<AuthUser>> {
        let prefix = key_prefix(token);
        let records = self
            .db
            .with_conn(|conn| {
                let mut stmt = conn.prepare(
                    "SELECT api_keys.id, api_keys.user_id, users.username, users.is_admin,
                            api_keys.key_hash, api_keys.key_prefix
                     FROM api_keys
                     JOIN users ON users.id = api_keys.user_id
                     WHERE api_keys.key_prefix = ?1 OR api_keys.key_prefix = ''",
                )?;
                let rows = stmt.query_map([&prefix], |row| {
                    Ok(ApiKeyRecord {
                        id: row.get(0)?,
                        user_id: row.get(1)?,
                        username: row.get(2)?,
                        is_admin: row.get::<_, i64>(3)? != 0,
                        key_hash: row.get(4)?,
                        key_prefix: row.get(5)?,
                    })
                })?;
                rows.collect::<rusqlite::Result<Vec<_>>>()
                    .map_err(Into::into)
            })
            .await?;

        let Some(record) = records
            .into_iter()
            .find(|candidate| verify_secret(token, &candidate.key_hash))
        else {
            return Ok(None);
        };

        if record.key_prefix.is_empty() {
            self.db
                .with_conn(|conn| {
                    conn.execute(
                        "UPDATE api_keys SET key_prefix = ?2 WHERE id = ?1",
                        params![record.id, &prefix],
                    )?;
                    Ok(())
                })
                .await?;
        }

        self.db
            .with_conn(|conn| {
                conn.execute(
                    "UPDATE api_keys SET last_used = datetime('now') WHERE id = ?1",
                    [record.id],
                )?;
                Ok(())
            })
            .await?;

        Ok(Some(AuthUser {
            id: record.user_id,
            username: record.username,
            is_admin: record.is_admin,
        }))
    }

    pub async fn get_user_by_username(
        &self,
        username: &str,
    ) -> AppResult<Option<(AuthUser, String)>> {
        self.db
            .with_conn(|conn| {
                conn.query_row(
                    "SELECT id, username, pw_hash, is_admin, created FROM users WHERE username = ?1",
                    [username],
                    |row| {
                        Ok(UserRecord {
                            id: row.get(0)?,
                            username: row.get(1)?,
                            pw_hash: row.get(2)?,
                            is_admin: row.get::<_, i64>(3)? != 0,
                        })
                    },
                )
                .optional()
                .map(|record| {
                    record.map(|record| {
                        (
                            AuthUser {
                                id: record.id,
                                username: record.username,
                                is_admin: record.is_admin,
                            },
                            record.pw_hash,
                        )
                    })
                })
                .map_err(Into::into)
            })
            .await
    }

    pub async fn get_user(&self, user_id: i64) -> AppResult<Option<UserDto>> {
        self.db
            .with_conn(|conn| {
                conn.query_row(
                    "SELECT id, username, is_admin, created FROM users WHERE id = ?1",
                    [user_id],
                    user_dto_from_row,
                )
                .optional()
                .map_err(Into::into)
            })
            .await
    }

    pub async fn list_users(&self) -> AppResult<Vec<UserDto>> {
        self.db
            .with_conn(|conn| {
                let mut stmt = conn.prepare(
                    "SELECT id, username, is_admin, created FROM users ORDER BY username",
                )?;
                let rows = stmt.query_map([], user_dto_from_row)?;
                rows.collect::<rusqlite::Result<Vec<_>>>()
                    .map_err(Into::into)
            })
            .await
    }

    pub async fn create_user(
        &self,
        username: &str,
        pw_hash: &str,
        is_admin: bool,
    ) -> AppResult<UserDto> {
        let username = username.trim();
        if username.is_empty() {
            return Err(AppError::BadRequest("username is required".to_string()));
        }

        self.db
            .with_conn(|conn| {
                conn.execute(
                    "INSERT INTO users (username, pw_hash, is_admin) VALUES (?1, ?2, ?3)",
                    params![username, pw_hash, if is_admin { 1 } else { 0 }],
                )?;
                let id = conn.last_insert_rowid();
                conn.query_row(
                    "SELECT id, username, is_admin, created FROM users WHERE id = ?1",
                    [id],
                    user_dto_from_row,
                )
                .map_err(Into::into)
            })
            .await
    }

    pub async fn set_user_admin(&self, user_id: i64, is_admin: bool) -> AppResult<UserDto> {
        self.db
            .with_conn(|conn| {
                let existing = conn
                    .query_row(
                        "SELECT id, username, is_admin, created FROM users WHERE id = ?1",
                        [user_id],
                        user_dto_from_row,
                    )
                    .optional()?
                    .ok_or_else(|| AppError::NotFound("user".to_string()))?;

                if existing.is_admin == is_admin {
                    return Ok(existing);
                }

                if existing.is_admin && !is_admin {
                    let admin_count: i64 = conn.query_row(
                        "SELECT COUNT(*) FROM users WHERE is_admin = 1",
                        [],
                        |row| row.get(0),
                    )?;
                    if admin_count <= 1 {
                        return Err(AppError::Conflict(
                            "cannot demote the last admin".to_string(),
                        ));
                    }
                }

                conn.execute(
                    "UPDATE users SET is_admin = ?2 WHERE id = ?1",
                    params![user_id, if is_admin { 1 } else { 0 }],
                )?;

                conn.query_row(
                    "SELECT id, username, is_admin, created FROM users WHERE id = ?1",
                    [user_id],
                    user_dto_from_row,
                )
                .map_err(Into::into)
            })
            .await
    }

    pub async fn list_api_keys(&self, user_id: i64) -> AppResult<Vec<ApiKeyDto>> {
        self.db
            .with_conn(|conn| {
                let mut stmt = conn.prepare(
                    "SELECT id, name, created, last_used FROM api_keys WHERE user_id = ?1 ORDER BY id",
                )?;
                let rows = stmt.query_map([user_id], api_key_dto_from_row)?;
                rows.collect::<rusqlite::Result<Vec<_>>>()
                    .map_err(Into::into)
            })
            .await
    }

    pub async fn create_api_key(
        &self,
        user_id: i64,
        name: &str,
        key_hash: &str,
        key_prefix: &str,
    ) -> AppResult<ApiKeyDto> {
        let name = name.trim();
        if name.is_empty() {
            return Err(AppError::BadRequest("key name is required".to_string()));
        }

        self.db
            .with_conn(|conn| {
                conn.execute(
                    "INSERT INTO api_keys (user_id, key_hash, key_prefix, name) VALUES (?1, ?2, ?3, ?4)",
                    params![user_id, key_hash, key_prefix, name],
                )?;
                let id = conn.last_insert_rowid();
                conn.query_row(
                    "SELECT id, name, created, last_used FROM api_keys WHERE id = ?1",
                    [id],
                    api_key_dto_from_row,
                )
                .map_err(Into::into)
            })
            .await
    }

    pub async fn delete_api_key(&self, user_id: i64, key_id: i64) -> AppResult<bool> {
        self.db
            .with_conn(|conn| {
                let changed = conn.execute(
                    "DELETE FROM api_keys WHERE id = ?1 AND user_id = ?2",
                    params![key_id, user_id],
                )?;
                Ok(changed > 0)
            })
            .await
    }

    pub async fn list_registered_devices(&self) -> AppResult<Vec<DbDevice>> {
        self.db
            .with_conn(|conn| {
                let mut stmt = conn.prepare(
                    "SELECT id, device_key, usb_serial, name, created FROM devices ORDER BY id",
                )?;
                let rows = stmt.query_map([], db_device_from_row)?;
                let mut devices = Vec::new();
                for device in rows {
                    let mut device = device?;
                    device.tags = load_tags(conn, device.id)?;
                    devices.push(device);
                }
                Ok(devices)
            })
            .await
    }

    pub async fn get_device(&self, device_id: i64) -> AppResult<Option<DbDevice>> {
        self.db
            .with_conn(|conn| self.load_device_from_conn(conn, device_id))
            .await
    }

    pub async fn create_device(
        &self,
        device_key: &str,
        usb_serial: Option<&str>,
        name: Option<&str>,
        tags: &Tags,
    ) -> AppResult<DbDevice> {
        self.db
            .with_conn(|conn| {
                conn.execute(
                    "INSERT INTO devices (device_key, usb_serial, name) VALUES (?1, ?2, ?3)",
                    params![device_key, usb_serial, name],
                )?;
                let id = conn.last_insert_rowid();
                replace_tags(conn, id, tags)?;
                self.load_device_from_conn(conn, id)
                    .map(|value| value.expect("newly inserted device must exist"))
            })
            .await
    }

    pub async fn update_device(
        &self,
        device_id: i64,
        name: Option<&str>,
        tags: Option<&Tags>,
    ) -> AppResult<DbDevice> {
        self.db
            .with_conn(|conn| {
                conn.execute(
                    "UPDATE devices SET name = ?2 WHERE id = ?1",
                    params![device_id, name],
                )?;
                if let Some(tags) = tags {
                    replace_tags(conn, device_id, tags)?;
                }
                self.load_device_from_conn(conn, device_id)?
                    .ok_or_else(|| AppError::NotFound("device".to_string()))
            })
            .await
    }

    pub async fn delete_device(&self, device_id: i64) -> AppResult<bool> {
        self.db
            .with_conn(|conn| {
                let changed = conn.execute("DELETE FROM devices WHERE id = ?1", [device_id])?;
                Ok(changed > 0)
            })
            .await
    }

    fn load_device_from_conn(
        &self,
        conn: &rusqlite::Connection,
        device_id: i64,
    ) -> AppResult<Option<DbDevice>> {
        let mut device = conn
            .query_row(
                "SELECT id, device_key, usb_serial, name, created FROM devices WHERE id = ?1",
                [device_id],
                db_device_from_row,
            )
            .optional()?;

        if let Some(device) = device.as_mut() {
            device.tags = load_tags(conn, device.id)?;
        }

        Ok(device)
    }

    pub async fn reconcile(&self) -> AppResult<Reconciliation> {
        let started = Instant::now();
        let scan = self.device_manager.scan().await?;
        let registered = self.list_registered_devices().await?;
        let registered_keys: HashSet<String> = registered
            .iter()
            .map(|device| device.device_key.clone())
            .collect();

        let mut devices = registered
            .into_iter()
            .map(|device| {
                let runtime = scan.get(&device.device_key);
                let state = if runtime.is_none() {
                    DeviceState::Offline
                } else if self.reservation_owner(device.id).is_some() {
                    DeviceState::Reserved
                } else {
                    DeviceState::Online
                };

                DeviceDto {
                    id: device.id,
                    device_key: device.device_key,
                    usb_serial: device
                        .usb_serial
                        .or_else(|| runtime.and_then(|info| info.usb_serial.clone())),
                    name: device.name,
                    created: device.created,
                    tags: device.tags,
                    state,
                    manufacturer: runtime.and_then(|info| info.manufacturer.clone()),
                    product: runtime.and_then(|info| info.product.clone()),
                    tty_path: runtime.map(|info| info.tty_path.display().to_string()),
                    usb_path: runtime.map(|info| info.usb_path.to_string()),
                }
            })
            .collect::<Vec<_>>();
        devices.sort_by(|left, right| left.id.cmp(&right.id));

        let mut discovered = scan
            .into_values()
            .filter(|device| !registered_keys.contains(&device.device_key.to_string()))
            .map(|device| DiscoveredDeviceDto {
                device_key: device.device_key.to_string(),
                usb_serial: device.usb_serial,
                manufacturer: device.manufacturer,
                product: device.product,
                tty_path: device.tty_path.display().to_string(),
                usb_path: device.usb_path.to_string(),
            })
            .collect::<Vec<_>>();
        discovered.sort_by(|left, right| left.device_key.cmp(&right.device_key));

        debug!(
            registered_count = devices.len(),
            discovered_count = discovered.len(),
            elapsed_ms = started.elapsed().as_millis(),
            "device reconciliation completed"
        );

        Ok(Reconciliation {
            devices,
            discovered,
        })
    }

    pub async fn list_reservations(&self) -> AppResult<Vec<ReservationDto>> {
        let entries: Vec<(i64, i64)> = self
            .reservations
            .iter()
            .map(|entry| (*entry.key(), *entry.value()))
            .collect();

        if entries.is_empty() {
            return Ok(Vec::new());
        }

        let device_ids: Vec<i64> = entries.iter().map(|(d, _)| *d).collect();
        let user_ids: Vec<i64> = entries.iter().map(|(_, u)| *u).collect();

        let (device_names, usernames) = self
            .db
            .with_conn(|conn| {
                let mut device_names = HashMap::new();
                for &id in &device_ids {
                    let name: Option<String> = conn
                        .query_row("SELECT name FROM devices WHERE id = ?1", [id], |row| {
                            row.get(0)
                        })
                        .optional()?
                        .flatten();
                    device_names.insert(id, name);
                }
                let mut usernames = HashMap::new();
                for &id in &user_ids {
                    let username: Option<String> = conn
                        .query_row("SELECT username FROM users WHERE id = ?1", [id], |row| {
                            row.get(0)
                        })
                        .optional()?;
                    usernames.insert(id, username);
                }
                Ok((device_names, usernames))
            })
            .await?;

        let mut reservations: Vec<ReservationDto> = entries
            .into_iter()
            .map(|(device_id, user_id)| ReservationDto {
                device_id,
                device_name: device_names.get(&device_id).cloned().flatten(),
                user_id,
                username: usernames
                    .get(&user_id)
                    .cloned()
                    .flatten()
                    .unwrap_or_else(|| format!("user-{user_id}")),
            })
            .collect();
        reservations.sort_by_key(|r| r.device_id);
        Ok(reservations)
    }

    pub async fn ensure_reservation_owner(&self, device_id: i64, user_id: i64) -> AppResult<()> {
        match self.reservation_owner(device_id) {
            Some(owner) if owner == user_id => Ok(()),
            Some(_) => Err(AppError::Forbidden),
            None => Err(AppError::Conflict("device is not reserved".to_string())),
        }
    }

    pub async fn device_is_online(&self, device_key: &str) -> bool {
        self.device_manager.is_connected(device_key).await
    }

    pub async fn power_device(&self, device_key: &str, action: PowerAction) -> AppResult<()> {
        self.device_manager
            .power_control(device_key, action)
            .await?;
        Ok(())
    }
}

fn replace_tags(conn: &rusqlite::Connection, device_id: i64, tags: &Tags) -> AppResult<()> {
    conn.execute("DELETE FROM device_tags WHERE device_id = ?1", [device_id])?;
    for (key, value) in tags {
        conn.execute(
            "INSERT INTO device_tags (device_id, key, value) VALUES (?1, ?2, ?3)",
            params![device_id, key, value],
        )?;
    }
    Ok(())
}

fn user_dto_from_row(row: &rusqlite::Row) -> rusqlite::Result<UserDto> {
    Ok(UserDto {
        id: row.get(0)?,
        username: row.get(1)?,
        is_admin: row.get::<_, i64>(2)? != 0,
        created: row.get(3)?,
    })
}

fn api_key_dto_from_row(row: &rusqlite::Row) -> rusqlite::Result<ApiKeyDto> {
    Ok(ApiKeyDto {
        id: row.get(0)?,
        name: row.get(1)?,
        created: row.get(2)?,
        last_used: row.get(3)?,
    })
}

fn db_device_from_row(row: &rusqlite::Row) -> rusqlite::Result<DbDevice> {
    Ok(DbDevice {
        id: row.get(0)?,
        device_key: row.get(1)?,
        usb_serial: row.get(2)?,
        name: row.get(3)?,
        created: row.get(4)?,
        tags: HashMap::new(),
    })
}

pub fn key_prefix(token: &str) -> String {
    token.chars().take(8).collect()
}

fn load_tags(conn: &rusqlite::Connection, device_id: i64) -> AppResult<Tags> {
    let mut stmt =
        conn.prepare("SELECT key, value FROM device_tags WHERE device_id = ?1 ORDER BY key")?;
    let rows = stmt.query_map([device_id], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;
    rows.collect::<rusqlite::Result<HashMap<_, _>>>()
        .map_err(Into::into)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use axum::http::header::AUTHORIZATION;
    use axum::http::HeaderMap;
    use remote_pi_device::mock::MockDeviceBackend;
    use remote_pi_device::DeviceManager;
    use tempfile::tempdir;

    use crate::auth::hash_secret;
    use crate::db::Db;

    use super::{key_prefix, AppState};

    #[tokio::test]
    async fn legacy_api_keys_with_empty_prefix_still_authenticate() {
        let temp = tempdir().unwrap();
        let db_path = temp.path().join("legacy.sqlite");

        {
            let conn = rusqlite::Connection::open(&db_path).unwrap();
            conn.execute_batch(
                "CREATE TABLE users (
                    id       INTEGER PRIMARY KEY AUTOINCREMENT,
                    username TEXT    UNIQUE NOT NULL,
                    pw_hash  TEXT    NOT NULL,
                    is_admin INTEGER NOT NULL DEFAULT 0,
                    created  TEXT    NOT NULL DEFAULT (datetime('now'))
                );
                CREATE TABLE api_keys (
                    id        INTEGER PRIMARY KEY AUTOINCREMENT,
                    user_id   INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
                    key_hash  TEXT    NOT NULL,
                    name      TEXT    NOT NULL,
                    created   TEXT    NOT NULL DEFAULT (datetime('now')),
                    last_used TEXT
                );",
            )
            .unwrap();

            let token = "legacy-test-token";
            let key_hash = hash_secret(token).unwrap();
            conn.execute(
                "INSERT INTO users (username, pw_hash, is_admin) VALUES (?1, ?2, 1)",
                rusqlite::params!["admin", hash_secret("admin").unwrap()],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO api_keys (user_id, key_hash, name) VALUES (1, ?1, 'legacy')",
                [key_hash],
            )
            .unwrap();
        }

        let db = Db::open(&db_path).await.unwrap();
        let state = AppState::new(
            db.clone(),
            DeviceManager::new(Arc::new(MockDeviceBackend::default())),
        );

        let mut headers = HeaderMap::new();
        headers.insert(AUTHORIZATION, "Bearer legacy-test-token".parse().unwrap());

        let user = state
            .authenticate_headers(&headers)
            .await
            .unwrap()
            .expect("legacy key should authenticate");
        assert_eq!(user.username, "admin");

        let stored_prefix: String = db
            .with_conn(|conn| {
                conn.query_row("SELECT key_prefix FROM api_keys WHERE id = 1", [], |row| {
                    row.get(0)
                })
                .map_err(Into::into)
            })
            .await
            .unwrap();
        assert_eq!(stored_prefix, key_prefix("legacy-test-token"));
    }
}
