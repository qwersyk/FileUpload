use crate::{App, Error, Result, storage};
use rusqlite::{Connection, TransactionBehavior, params};
use std::{fs, net::IpAddr, path::Path, sync::Arc, time::Duration};
use time::{PlainDateTime, UtcDateTime, macros::format_description};
use tokio::sync::Mutex;

// Keep UTC without an offset in SQLite, as in the original Flask database.
pub type Time = PlainDateTime;
pub fn now() -> Time {
    let t = UtcDateTime::now();
    Time::new(t.date(), t.time())
}
pub fn iso(dt: Time) -> String {
    dt.format(format_description!(
        version = 2,
        "[year]-[month]-[day]T[hour]:[minute]:[second]Z"
    ))
    .expect("fixed UTC format")
}

#[derive(Clone)]
pub struct Db(Arc<Mutex<Connection>>);

impl Db {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?
        }
        let mut db = Connection::open(path)?;
        db.busy_timeout(Duration::from_secs(8))?;
        db.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON; PRAGMA synchronous=NORMAL;",
        )?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute_batch(include_str!("schema.sql"))?;
        for (table, column, ty) in [
            (
                "upload_session",
                "allow_upload",
                "INTEGER NOT NULL DEFAULT 1",
            ),
            (
                "upload_session",
                "allow_download",
                "INTEGER NOT NULL DEFAULT 1",
            ),
            ("upload_session", "note", "TEXT"),
            ("upload_session", "color", "TEXT"),
            ("upload", "trusted", "INTEGER NOT NULL DEFAULT 0"),
            ("upload", "download_count", "INTEGER NOT NULL DEFAULT 0"),
            ("passkey", "backup_eligible", "INTEGER"),
            ("passkey", "backup_state", "INTEGER"),
        ] {
            let exists: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM pragma_table_info(?1) WHERE name=?2)",
                [table, column],
                |r| r.get(0),
            )?;
            if !exists {
                tx.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} {ty}"))?;
            }
        }
        // Old installations could leave stale counters after an interrupted move.
        // Reconcile on startup without reading file contents or rewriting healthy rows.
        tx.execute_batch(
            "UPDATE upload_session SET download_count=0 WHERE download_count IS NULL;
             WITH sizes AS MATERIALIZED (
                SELECT s.id,coalesce(sum(u.file_size),0) AS bytes
                FROM upload_session s LEFT JOIN upload u ON u.session_id=s.id AND u.upload_type='file'
                GROUP BY s.id
             )
             UPDATE upload_session SET current_size=sizes.bytes
             FROM sizes WHERE upload_session.id=sizes.id AND current_size IS NOT sizes.bytes;",
        )?;
        tx.commit()?;
        Ok(Self(Arc::new(Mutex::new(db))))
    }

    pub fn initial(&mut self) -> &mut Connection {
        Arc::get_mut(&mut self.0)
            .expect("only during startup")
            .get_mut()
    }

    // Wait off the blocking pool. A slow upload, ZIP stream or password check
    // must never hold this lock.
    pub async fn run<T, F>(&self, f: F) -> Result<T>
    where
        F: FnOnce(&mut Connection) -> Result<T> + Send + 'static,
        T: Send + 'static,
    {
        let mut conn = self.0.clone().lock_owned().await;
        tokio::task::spawn_blocking(move || f(&mut conn)).await?
    }

    pub async fn write<T, F>(&self, f: F) -> Result<T>
    where
        F: FnOnce(&Connection) -> Result<T> + Send + 'static,
        T: Send + 'static,
    {
        self.run(move |db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let result = f(&tx)?;
            tx.commit()?;
            Ok(result)
        })
        .await
    }

    pub async fn throttle(&self, key: String, limit: i64, seconds: i64) -> Result<()> {
        self.run(move |db| reserve_attempt(db, &key, limit, seconds))
            .await
    }
}

pub fn reserve_attempt(db: &Connection, key: &str, limit: i64, seconds: i64) -> Result<()> {
    let t = now();
    let cutoff = t - time::SignedDuration::seconds(seconds);
    let count: i64 = db.query_row(
        "INSERT INTO rate_limit(key,window_start,count) VALUES(?1,?2,1)
              ON CONFLICT(key) DO UPDATE SET
                count=CASE WHEN window_start<?3 THEN 1 ELSE count+1 END,
                window_start=CASE WHEN window_start<?3 THEN ?2 ELSE window_start END
              RETURNING count",
        params![key, t, cutoff],
        |row| row.get(0),
    )?;
    if count > limit {
        return Err(Error::busy());
    }
    Ok(())
}

pub fn log(
    db: &Connection,
    user: i64,
    action: &str,
    detail: &str,
    code: Option<&str>,
    (actor, ip): (&str, IpAddr),
) -> Result<()> {
    db.execute(
        "INSERT INTO event(user_id,kind,detail,share_code,actor,ip,created_at) VALUES(?,?,?,?,?,?,?)",
        params![
            user,
            action,
            detail.chars().take(300).collect::<String>(),
            code,
            actor.chars().take(80).collect::<String>(),
            ip.to_string(),
            now()
        ],
    )?;
    Ok(())
}

pub fn purge_items(db: &Connection, user: Option<i64>) -> Result<usize> {
    let mut delete = db.prepare(
        "DELETE FROM upload WHERE expires_at IS NOT NULL AND expires_at<=?1
        AND (?2 IS NULL OR session_id IN (SELECT id FROM upload_session WHERE user_id=?2))
        RETURNING session_id, CASE WHEN upload_type='file' THEN coalesce(file_size,0) ELSE 0 END",
    )?;
    let mut count = 0;
    let mut released = std::collections::HashMap::<i64, i64>::new();
    let mut rows = delete.query(params![now(), user])?;
    while let Some(row) = rows.next()? {
        *released.entry(row.get(0)?).or_default() += row.get::<_, i64>(1)?;
        count += 1;
    }
    for (share, bytes) in released {
        if bytes > 0 {
            crate::items::add_size(db, share, -bytes)?;
        }
    }
    Ok(count)
}

fn purge(db: &Connection) -> Result<usize> {
    let count = purge_items(db, None)?;
    db.execute_batch(
        "DELETE FROM browser WHERE expires_at<=datetime('now');
       DELETE FROM consent WHERE expires_at<=datetime('now'); DELETE FROM key_challenge WHERE expires_at<=datetime('now');
       DELETE FROM o_auth_code WHERE expires_at<=datetime('now');
       DELETE FROM api_token WHERE kind='oauth' AND coalesce(refresh_expires_at,expires_at)<=datetime('now');
       DELETE FROM rate_limit WHERE window_start < datetime('now','-2 days');
       DELETE FROM event WHERE created_at<datetime('now','-90 days');
       DELETE FROM o_auth_client WHERE created_at<datetime('now','-30 days')
          AND client_id NOT IN (SELECT client_id FROM api_token WHERE client_id IS NOT NULL)
          AND client_id NOT IN (SELECT client_id FROM o_auth_code);",
    )?;
    Ok(count)
}

impl App {
    pub async fn cleanup(&self) -> Result<usize> {
        let removed = self.db.write(purge).await?;
        self.remove_garbage().await?;
        Ok(removed)
    }
    pub async fn remove_garbage(&self) -> Result<()> {
        let root = self.cfg.uploads.clone();
        let pending = self
            .db
            .run(|db| {
                let mut stmt = db.prepare("SELECT filename,upload_id FROM garbage")?;
                Ok(stmt
                    .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?
                    .collect::<rusqlite::Result<Vec<_>>>()?)
            })
            .await?;
        if pending.is_empty() {
            return Ok(());
        }
        let mut done = Vec::new();
        for (name, id) in pending {
            let Some(path) = storage::path(&root, &name) else {
                continue;
            };
            let mut success = true;
            for file in [path, storage::thumbnail_path(&root, id, &name)] {
                if let Err(e) = tokio::fs::remove_file(file).await
                    && e.kind() != std::io::ErrorKind::NotFound
                {
                    eprintln!("Could not remove file for item {id}: {e}");
                    success = false;
                }
            }
            if success {
                done.push(name)
            }
        }
        self.db
            .write(move |db| {
                for name in done {
                    db.execute("DELETE FROM garbage WHERE filename=?", [name])?;
                }
                Ok(())
            })
            .await
    }
}
