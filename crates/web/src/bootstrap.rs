use tracing::info;

use crate::auth::{generate_token, hash_secret};
use crate::db::Db;
use crate::error::AppResult;

pub async fn ensure_bootstrap_admin(
    db: &Db,
    password: Option<String>,
) -> AppResult<Option<String>> {
    db.with_conn(|conn| {
        let exists = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM users WHERE username = 'admin')",
            [],
            |row| row.get::<_, i64>(0),
        )?;

        if exists != 0 {
            return Ok(None);
        }

        let password = password.unwrap_or_else(|| generate_token(18));
        let hash = hash_secret(&password)?;
        conn.execute(
            "INSERT INTO users (username, pw_hash, is_admin) VALUES (?1, ?2, 1)",
            (&"admin", &hash),
        )?;
        info!("created bootstrap admin account");
        Ok(Some(password))
    })
    .await
}
