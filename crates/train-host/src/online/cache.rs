use std::path::Path;

use anyhow::{Result, anyhow};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};

/// 在线结果缓存；SQLite 适配器由 CLI 外壳提供，测试可注入内存实现。
pub trait OnlineCache: Send {
    fn get(&self, namespace: &str, key: &str) -> Option<String>;
    fn set(&self, namespace: &str, key: &str, value: &str, ttl_ms: i64);
}

/// 在线结果写入快照库的 `upstream_cache`；缓存故障只降级为不缓存。
pub struct SqliteOnlineCache {
    conn: Connection,
    now_ms: i64,
}

impl SqliteOnlineCache {
    pub fn open(path: &Path, now_ms: i64) -> Result<Self> {
        let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)
            .map_err(|error| anyhow!("打开快照数据库失败：{error}"))?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS upstream_cache (
               namespace TEXT NOT NULL,
               key TEXT NOT NULL,
               value TEXT NOT NULL,
               fetched_at INTEGER NOT NULL,
               expires_at INTEGER NOT NULL,
               PRIMARY KEY (namespace, key)
             );",
        )?;
        Ok(Self { conn, now_ms })
    }
}

impl OnlineCache for SqliteOnlineCache {
    fn get(&self, namespace: &str, key: &str) -> Option<String> {
        let row = self
            .conn
            .query_row(
                "SELECT value, expires_at FROM upstream_cache
                 WHERE namespace = ?1 AND key = ?2",
                params![namespace, key],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)),
            )
            .optional()
            .ok()
            .flatten();
        let (value, expires_at) = row?;
        if expires_at <= self.now_ms {
            let _ = self.conn.execute(
                "DELETE FROM upstream_cache WHERE namespace = ?1 AND key = ?2",
                params![namespace, key],
            );
            return None;
        }
        Some(value)
    }

    fn set(&self, namespace: &str, key: &str, value: &str, ttl_ms: i64) {
        let expires_at = self.now_ms.saturating_add(ttl_ms.max(0));
        let _ = self.conn.execute(
            "DELETE FROM upstream_cache WHERE expires_at <= ?1",
            params![self.now_ms],
        );
        let _ = self.conn.execute(
            "INSERT INTO upstream_cache (namespace, key, value, fetched_at, expires_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(namespace, key) DO UPDATE SET
               value = excluded.value,
               fetched_at = excluded.fetched_at,
               expires_at = excluded.expires_at",
            params![namespace, key, value, self.now_ms, expires_at],
        );
    }
}
