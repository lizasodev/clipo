//! Persistent clipboard history: SQLite for the index, PNG files for images.
//!
//! Everything lives under `~/.local/share/clipo`, so history survives reboots.

use rusqlite::{params, Connection, OptionalExtension};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const MAX_TEXT_BYTES: usize = 5 * 1024 * 1024;
pub const MAX_IMAGE_BYTES: usize = 32 * 1024 * 1024;
/// Unpinned clips beyond this many are dropped, oldest first.
pub const MAX_CLIPS: usize = 1000;

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Text,
    Image,
}

#[derive(Clone, Debug)]
pub struct Clip {
    pub id: i64,
    pub kind: Kind,
    pub text: String,
    pub image: Option<PathBuf>,
    pub width: u32,
    pub height: u32,
    pub created_ms: i64,
    pub pinned: bool,
}

/// What the window is showing: every field narrows the list.
#[derive(Clone, Debug, Default)]
pub struct Query {
    pub text: String,
    pub kind: Option<Kind>,
    pub pinned_only: bool,
    pub since_ms: Option<i64>,
}

impl Query {
    #[cfg(test)]
    pub fn text(t: &str) -> Query {
        Query { text: t.into(), ..Default::default() }
    }
}

pub struct Store {
    db: Connection,
    dir: PathBuf,
}

pub fn default_dir() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("clipo")
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn hash(kind: &str, data: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(kind.as_bytes());
    h.update(data);
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

impl Store {
    pub fn open(dir: &Path) -> rusqlite::Result<Store> {
        let io = |e: std::io::Error| rusqlite::Error::ToSqlConversionFailure(Box::new(e));
        std::fs::create_dir_all(dir.join("images")).map_err(io)?;
        let db = Connection::open(dir.join("clips.db"))?;
        // The daemon writes while the window reads, so wait on locks instead of failing.
        db.busy_timeout(std::time::Duration::from_secs(5))?;
        db.pragma_update(None, "journal_mode", "WAL")?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS clips (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                kind TEXT NOT NULL,
                text TEXT NOT NULL DEFAULT '',
                image TEXT,
                width INTEGER NOT NULL DEFAULT 0,
                height INTEGER NOT NULL DEFAULT 0,
                hash TEXT NOT NULL UNIQUE,
                created INTEGER NOT NULL,
                pinned INTEGER NOT NULL DEFAULT 0
            );",
        )?;
        Ok(Store { db, dir: dir.to_path_buf() })
    }

    /// Changes whenever another connection commits, so the window can poll cheaply.
    pub fn data_version(&self) -> i64 {
        self.db
            .pragma_query_value(None, "data_version", |r| r.get(0))
            .unwrap_or(0)
    }

    /// Returns false when the text was ignored (empty or too large).
    pub fn add_text(&self, text: &str) -> rusqlite::Result<bool> {
        if text.trim().is_empty() || text.len() > MAX_TEXT_BYTES {
            return Ok(false);
        }
        let h = hash("text", text.as_bytes());
        if !self.bump(&h)? {
            self.db.execute(
                "INSERT INTO clips (kind, text, hash, created) VALUES ('text', ?1, ?2, ?3)",
                params![text, h, self.stamp()],
            )?;
        }
        self.prune(MAX_CLIPS)?;
        Ok(true)
    }

    /// Returns false when the bytes are not a readable image.
    pub fn add_image(&self, png: &[u8]) -> rusqlite::Result<bool> {
        if png.is_empty() || png.len() > MAX_IMAGE_BYTES {
            return Ok(false);
        }
        let Some((w, h_px)) = image::ImageReader::new(std::io::Cursor::new(png))
            .with_guessed_format()
            .ok()
            .and_then(|r| r.into_dimensions().ok())
        else {
            return Ok(false);
        };
        let h = hash("image", png);
        if !self.bump(&h)? {
            let name = format!("{h}.png");
            let path = self.dir.join("images").join(&name);
            // Write beside the target and rename so a crash never leaves a half image.
            let tmp = path.with_extension("tmp");
            std::fs::write(&tmp, png)
                .and_then(|_| std::fs::rename(&tmp, &path))
                .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
            self.db.execute(
                "INSERT INTO clips (kind, image, width, height, hash, created)
                 VALUES ('image', ?1, ?2, ?3, ?4, ?5)",
                params![name, w, h_px, h, self.stamp()],
            )?;
        }
        self.prune(MAX_CLIPS)?;
        Ok(true)
    }

    /// A timestamp strictly newer than every stored clip, so order never ties.
    fn stamp(&self) -> i64 {
        let newest: i64 = self
            .db
            .query_row("SELECT COALESCE(MAX(created), 0) FROM clips", [], |r| r.get(0))
            .unwrap_or(0);
        now_ms().max(newest + 1)
    }

    /// A repeated copy moves the existing clip to the top instead of duplicating it.
    fn bump(&self, h: &str) -> rusqlite::Result<bool> {
        Ok(self
            .db
            .execute("UPDATE clips SET created = ?1 WHERE hash = ?2", params![self.stamp(), h])?
            > 0)
    }

    pub fn list(&self, q: &Query, limit: usize) -> rusqlite::Result<Vec<Clip>> {
        let like = format!("%{}%", q.text.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
        let kind = q.kind.as_ref().map(|k| if *k == Kind::Image { "image" } else { "text" });
        let mut stmt = self.db.prepare(
            "SELECT id, kind, text, image, width, height, created, pinned FROM clips
             WHERE text LIKE ?1 ESCAPE '\\'
               AND (?2 IS NULL OR kind = ?2)
               AND (?3 = 0 OR pinned = 1)
               AND created >= ?4
             ORDER BY pinned DESC, created DESC, id DESC LIMIT ?5",
        )?;
        let rows = stmt.query_map(
            params![like, kind, q.pinned_only as i64, q.since_ms.unwrap_or(0), limit as i64],
            |r| {
                let kind: String = r.get(1)?;
                let image: Option<String> = r.get(3)?;
                Ok(Clip {
                    id: r.get(0)?,
                    kind: if kind == "image" { Kind::Image } else { Kind::Text },
                    text: r.get(2)?,
                    image: image.map(|n| self.dir.join("images").join(n)),
                    width: r.get(4)?,
                    height: r.get(5)?,
                    created_ms: r.get(6)?,
                    pinned: r.get::<_, i64>(7)? != 0,
                })
            },
        )?;
        rows.collect()
    }

    pub fn delete(&self, id: i64) -> rusqlite::Result<()> {
        let image: Option<String> = self
            .db
            .query_row("SELECT image FROM clips WHERE id = ?1", [id], |r| r.get(0))
            .optional()?
            .flatten();
        self.db.execute("DELETE FROM clips WHERE id = ?1", [id])?;
        if let Some(name) = image {
            let _ = std::fs::remove_file(self.dir.join("images").join(name));
        }
        Ok(())
    }

    pub fn set_pinned(&self, id: i64, pinned: bool) -> rusqlite::Result<()> {
        self.db
            .execute("UPDATE clips SET pinned = ?1 WHERE id = ?2", params![pinned as i64, id])?;
        Ok(())
    }

    /// Removes every unpinned clip.
    pub fn clear(&self) -> rusqlite::Result<()> {
        let ids: Vec<i64> = {
            let mut s = self.db.prepare("SELECT id FROM clips WHERE pinned = 0")?;
            s.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?
        };
        ids.into_iter().try_for_each(|id| self.delete(id))
    }

    fn prune(&self, keep: usize) -> rusqlite::Result<()> {
        let ids: Vec<i64> = {
            let mut s = self.db.prepare(
                "SELECT id FROM clips WHERE pinned = 0 ORDER BY created DESC, id DESC LIMIT -1 OFFSET ?1",
            )?;
            s.query_map([keep as i64], |r| r.get(0))?.collect::<Result<_, _>>()?
        };
        ids.into_iter().try_for_each(|id| self.delete(id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp() -> PathBuf {
        // Tests run in parallel, so a counter keeps their directories apart.
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let p = std::env::temp_dir().join(format!("clipo-test-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        p
    }

    fn tiny_png() -> Vec<u8> {
        let mut out = Vec::new();
        let img = image::RgbaImage::from_pixel(3, 2, image::Rgba([255, 0, 0, 255]));
        img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
        out
    }

    #[test]
    fn text_survives_reopening() {
        let dir = temp();
        Store::open(&dir).unwrap().add_text("hola").unwrap();
        let clips = Store::open(&dir).unwrap().list(&Query::default(), 10).unwrap();
        assert_eq!(clips.len(), 1);
        assert_eq!(clips[0].text, "hola");
    }

    #[test]
    fn duplicates_move_to_the_top() {
        let s = Store::open(&temp()).unwrap();
        s.add_text("a").unwrap();
        s.add_text("b").unwrap();
        s.add_text("a").unwrap();
        let texts: Vec<_> = s.list(&Query::default(), 10).unwrap().into_iter().map(|c| c.text).collect();
        assert_eq!(texts, ["a", "b"]);
    }

    #[test]
    fn blank_text_is_ignored() {
        let s = Store::open(&temp()).unwrap();
        assert!(!s.add_text("  \n").unwrap());
        assert!(s.list(&Query::default(), 10).unwrap().is_empty());
    }

    #[test]
    fn images_are_stored_and_removed() {
        let s = Store::open(&temp()).unwrap();
        assert!(s.add_image(&tiny_png()).unwrap());
        let clip = s.list(&Query::default(), 10).unwrap().remove(0);
        assert_eq!((clip.width, clip.height), (3, 2));
        let path = clip.image.clone().unwrap();
        assert!(path.exists());
        s.delete(clip.id).unwrap();
        assert!(!path.exists());
    }

    #[test]
    fn garbage_is_not_an_image() {
        let s = Store::open(&temp()).unwrap();
        assert!(!s.add_image(b"not a png").unwrap());
    }

    #[test]
    fn pinned_first_and_kept_when_clearing() {
        let s = Store::open(&temp()).unwrap();
        s.add_text("old").unwrap();
        s.add_text("new").unwrap();
        let old = s.list(&Query::text("old"), 10).unwrap()[0].id;
        s.set_pinned(old, true).unwrap();
        assert_eq!(s.list(&Query::default(), 10).unwrap()[0].text, "old");
        s.clear().unwrap();
        let left = s.list(&Query::default(), 10).unwrap();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].text, "old");
    }

    #[test]
    fn filters_by_kind_pin_and_date() {
        let s = Store::open(&temp()).unwrap();
        s.add_text("note").unwrap();
        s.add_image(&tiny_png()).unwrap();
        let by_kind = |k| Query { kind: Some(k), ..Default::default() };
        assert_eq!(s.list(&by_kind(Kind::Image), 10).unwrap().len(), 1);
        assert_eq!(s.list(&by_kind(Kind::Text), 10).unwrap().len(), 1);
        let pinned = Query { pinned_only: true, ..Default::default() };
        assert!(s.list(&pinned, 10).unwrap().is_empty());
        let future = Query { since_ms: Some(now_ms() + 100_000), ..Default::default() };
        assert!(s.list(&future, 10).unwrap().is_empty());
        let past = Query { since_ms: Some(1), ..Default::default() };
        assert_eq!(s.list(&past, 10).unwrap().len(), 2);
    }

    #[test]
    fn search_filters_text() {
        let s = Store::open(&temp()).unwrap();
        s.add_text("alpha 100%").unwrap();
        s.add_text("beta").unwrap();
        assert_eq!(s.list(&Query::text("alp"), 10).unwrap().len(), 1);
        assert_eq!(s.list(&Query::text("100%"), 10).unwrap().len(), 1);
    }
}
