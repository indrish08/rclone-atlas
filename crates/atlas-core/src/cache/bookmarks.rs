//! Bookmarks (and favourite remotes: a bookmark of a remote root). They store
//! the remote *name*, so clearing the metadata cache never removes them.

use std::sync::Arc;

use sqlx::sqlite::SqliteRow;
use sqlx::{Row, SqlitePool};

use crate::error::{AppError, AppResult};
use crate::models::*;

const MAX_NAME_CHARS: usize = 255;

pub struct BookmarkStore {
    pool: SqlitePool,
}

fn from_row(r: &SqliteRow) -> Bookmark {
    Bookmark {
        id: r.get("id"),
        location: RemotePath {
            remote: r.get("remote"),
            path: r.get("path"),
        },
        name: r.get("name"),
        position: r.get("position"),
        created_at: r.get("created_at"),
    }
}

const COLS: &str = "id, remote, path, name, position, created_at";

fn clean_name(name: &str) -> AppResult<String> {
    let name = name.trim();
    if name.is_empty()
        || name.chars().count() > MAX_NAME_CHARS
        || name.chars().any(|c| c.is_control())
    {
        return Err(AppError::InvalidInput("invalid bookmark name".into()));
    }
    Ok(name.to_string())
}

impl BookmarkStore {
    pub fn new(pool: SqlitePool) -> Arc<Self> {
        Arc::new(Self { pool })
    }

    pub async fn list(&self) -> AppResult<Vec<Bookmark>> {
        let rows = sqlx::query(&format!(
            "SELECT {COLS} FROM bookmarks ORDER BY position, id"
        ))
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.iter().map(from_row).collect())
    }

    /// Appends at the end. Adding an existing location returns the existing bookmark.
    pub async fn add(&self, location: RemotePath, name: String) -> AppResult<Bookmark> {
        let location = location.validated()?;
        let name = clean_name(&name)?;
        let mut tx = self.pool.begin().await?;
        sqlx::query(
            "INSERT INTO bookmarks (remote, path, name, position, created_at) \
             VALUES (?, ?, ?, (SELECT COALESCE(MAX(position), -1) + 1 FROM bookmarks), ?) \
             ON CONFLICT(remote, path) DO NOTHING",
        )
        .bind(&location.remote)
        .bind(&location.path)
        .bind(&name)
        .bind(now_ms())
        .execute(&mut *tx)
        .await?;
        let row = sqlx::query(&format!(
            "SELECT {COLS} FROM bookmarks WHERE remote = ? AND path = ?"
        ))
        .bind(&location.remote)
        .bind(&location.path)
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(from_row(&row))
    }

    pub async fn rename(&self, id: i64, name: String) -> AppResult<()> {
        let name = clean_name(&name)?;
        let n = sqlx::query("UPDATE bookmarks SET name = ? WHERE id = ?")
            .bind(name)
            .bind(id)
            .execute(&self.pool)
            .await?
            .rows_affected();
        if n == 0 {
            return Err(AppError::NotFound(format!("bookmark {id}")));
        }
        Ok(())
    }

    /// Removes the bookmark (a no-op if already gone) and closes the gap in
    /// the positions.
    pub async fn remove(&self, id: i64) -> AppResult<()> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("DELETE FROM bookmarks WHERE id = ?")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        let ids: Vec<i64> = sqlx::query_scalar("SELECT id FROM bookmarks ORDER BY position, id")
            .fetch_all(&mut *tx)
            .await?;
        write_positions(&mut tx, &ids).await?;
        tx.commit().await?;
        Ok(())
    }

    /// `ids` is the complete new order. Duplicates are rejected; ids that no
    /// longer exist are ignored; bookmarks missing from `ids` (e.g. added from
    /// another window meanwhile) keep their relative order after the listed ones.
    pub async fn reorder(&self, ids: Vec<i64>) -> AppResult<()> {
        let mut seen = std::collections::HashSet::new();
        if !ids.iter().all(|i| seen.insert(*i)) {
            return Err(AppError::InvalidInput("duplicate bookmark id".into()));
        }
        let mut tx = self.pool.begin().await?;
        let existing: Vec<i64> =
            sqlx::query_scalar("SELECT id FROM bookmarks ORDER BY position, id")
                .fetch_all(&mut *tx)
                .await?;
        let known: std::collections::HashSet<i64> = existing.iter().copied().collect();
        let mut order: Vec<i64> = ids.into_iter().filter(|i| known.contains(i)).collect();
        let listed: std::collections::HashSet<i64> = order.iter().copied().collect();
        order.extend(existing.into_iter().filter(|i| !listed.contains(i)));
        write_positions(&mut tx, &order).await?;
        tx.commit().await?;
        Ok(())
    }
}

async fn write_positions(tx: &mut sqlx::SqliteConnection, ids: &[i64]) -> AppResult<()> {
    for (pos, id) in ids.iter().enumerate() {
        sqlx::query("UPDATE bookmarks SET position = ? WHERE id = ?")
            .bind(pos as i64)
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;

    fn loc(r: &str, p: &str) -> RemotePath {
        RemotePath::new(r, p).unwrap()
    }

    #[tokio::test]
    async fn add_list_rename_remove() {
        let s = BookmarkStore::new(open_in_memory().await.unwrap());
        let a = s.add(loc("gd", "docs"), "Docs".into()).await.unwrap();
        let b = s.add(loc("gd", ""), " Drive ".into()).await.unwrap();
        assert_eq!((a.position, b.position), (0, 1));
        assert_eq!(b.name, "Drive");
        // Existing location: returns the existing bookmark, no duplicate.
        let again = s.add(loc("gd", "docs"), "Other name".into()).await.unwrap();
        assert_eq!(again, a);
        assert_eq!(s.list().await.unwrap().len(), 2);
        s.rename(a.id, "Documents".into()).await.unwrap();
        assert_eq!(s.list().await.unwrap()[0].name, "Documents");
        assert!(matches!(
            s.rename(999, "x".into()).await,
            Err(AppError::NotFound(_))
        ));
        assert!(matches!(
            s.rename(a.id, "  ".into()).await,
            Err(AppError::InvalidInput(_))
        ));
        s.remove(a.id).await.unwrap();
        let rest = s.list().await.unwrap();
        assert_eq!(rest.len(), 1);
        assert_eq!(rest[0].position, 0);
        s.remove(a.id).await.unwrap();
    }

    #[tokio::test]
    async fn reorder_rewrites_positions() {
        let s = BookmarkStore::new(open_in_memory().await.unwrap());
        let mut ids = vec![];
        for n in ["a", "b", "c"] {
            ids.push(s.add(loc("r", n), n.into()).await.unwrap().id);
        }
        s.reorder(vec![ids[2], ids[0], ids[1]]).await.unwrap();
        let l = s.list().await.unwrap();
        assert_eq!(
            l.iter().map(|b| b.name.as_str()).collect::<Vec<_>>(),
            ["c", "a", "b"]
        );
        assert_eq!(l.iter().map(|b| b.position).collect::<Vec<_>>(), [0, 1, 2]);
        // Unknown ids ignored, omitted ones appended in current order.
        s.reorder(vec![999, ids[1]]).await.unwrap();
        let l = s.list().await.unwrap();
        assert_eq!(
            l.iter().map(|b| b.name.as_str()).collect::<Vec<_>>(),
            ["b", "c", "a"]
        );
        assert!(s.reorder(vec![ids[0], ids[0]]).await.is_err());
        // New bookmark goes to the end.
        let d = s.add(loc("r", "d"), "d".into()).await.unwrap();
        assert_eq!(d.position, 3);
    }

    #[tokio::test]
    async fn rejects_invalid_location() {
        let s = BookmarkStore::new(open_in_memory().await.unwrap());
        let bad = RemotePath {
            remote: "gd".into(),
            path: "a/../b".into(),
        };
        assert!(s.add(bad, "x".into()).await.is_err());
    }
}
