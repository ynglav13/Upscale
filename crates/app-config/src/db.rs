use crate::app_data_dir;
use anyhow::Result;
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HighlightKind {
    Kill,
    MultiKill2,
    MultiKill3,
    MultiKill4,
    Ace,
    Clutch,
    Death,
    RoundStart,
    Bookmark,
}

impl HighlightKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            HighlightKind::Kill => "kill",
            HighlightKind::MultiKill2 => "2k",
            HighlightKind::MultiKill3 => "3k",
            HighlightKind::MultiKill4 => "4k",
            HighlightKind::Ace => "ace",
            HighlightKind::Clutch => "clutch",
            HighlightKind::Death => "death",
            HighlightKind::RoundStart => "round_start",
            HighlightKind::Bookmark => "bookmark",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s {
            "2k" => HighlightKind::MultiKill2,
            "3k" => HighlightKind::MultiKill3,
            "4k" => HighlightKind::MultiKill4,
            "ace" => HighlightKind::Ace,
            "clutch" => HighlightKind::Clutch,
            "death" => HighlightKind::Death,
            "round_start" => HighlightKind::RoundStart,
            "bookmark" => HighlightKind::Bookmark,
            _ => HighlightKind::Kill,
        }
    }

    pub fn display_badge(&self) -> &'static str {
        match self {
            HighlightKind::Kill => "1K",
            HighlightKind::MultiKill2 => "2K",
            HighlightKind::MultiKill3 => "3K",
            HighlightKind::MultiKill4 => "4K",
            HighlightKind::Ace => "ACE",
            HighlightKind::Clutch => "CLUTCH",
            HighlightKind::Death => "DEATH",
            HighlightKind::RoundStart => "ROUND",
            HighlightKind::Bookmark => "BOOKMARK",
        }
    }
}

fn default_game_id() -> String {
    "valorant".to_string()
}

fn default_game_name() -> String {
    "Valorant".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MatchRecord {
    pub id: i64,
    pub match_id: String,
    #[serde(default = "default_game_id")]
    pub game_id: String,
    #[serde(default = "default_game_name")]
    pub game_name: String,
    pub map_name: String,
    pub game_mode: String,
    pub agent_name: String,
    pub score_display: String,
    pub won: Option<bool>,
    pub kills: i32,
    pub deaths: i32,
    pub assists: i32,
    pub video_path: String,
    pub started_at_ms: i64,
    pub duration_ms: i64,
    pub file_size_bytes: u64,
    pub starred: bool,
    pub is_manual: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HighlightEventRecord {
    pub id: i64,
    pub match_db_id: i64,
    pub kind: HighlightKind,
    pub round_num: i32,
    pub video_offset_ms: i64,
    pub title: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClipRecord {
    pub id: i64,
    pub match_db_id: Option<i64>,
    pub title: String,
    pub file_path: String,
    pub start_ms: i64,
    pub end_ms: i64,
    pub created_at_ms: i64,
    pub file_size_bytes: u64,
}

pub struct Database {
    conn: Connection,
}

impl Database {
    pub fn default_path() -> PathBuf {
        app_data_dir().join("upscale.db")
    }

    pub fn open_default() -> Result<Self> {
        Self::open(&Self::default_path())
    }

    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        let db = Self { conn };
        db.migrate()?;
        Ok(db)
    }

    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        let db = Self { conn };
        db.migrate()?;
        Ok(db)
    }

    fn migrate(&self) -> Result<()> {
        self.conn.execute_batch(
            "
            PRAGMA foreign_keys = ON;
            CREATE TABLE IF NOT EXISTS matches (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                match_id TEXT NOT NULL,
                game_id TEXT NOT NULL DEFAULT 'valorant',
                game_name TEXT NOT NULL DEFAULT 'Valorant',
                map_name TEXT NOT NULL,
                game_mode TEXT NOT NULL,
                agent_name TEXT NOT NULL,
                score_display TEXT NOT NULL DEFAULT '',
                won INTEGER,
                kills INTEGER NOT NULL DEFAULT 0,
                deaths INTEGER NOT NULL DEFAULT 0,
                assists INTEGER NOT NULL DEFAULT 0,
                video_path TEXT NOT NULL,
                started_at_ms INTEGER NOT NULL,
                duration_ms INTEGER NOT NULL DEFAULT 0,
                file_size_bytes INTEGER NOT NULL DEFAULT 0,
                starred INTEGER NOT NULL DEFAULT 0,
                is_manual INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE IF NOT EXISTS highlight_events (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                match_db_id INTEGER NOT NULL REFERENCES matches(id) ON DELETE CASCADE,
                kind TEXT NOT NULL,
                round_num INTEGER NOT NULL DEFAULT 0,
                video_offset_ms INTEGER NOT NULL,
                title TEXT NOT NULL,
                detail TEXT NOT NULL DEFAULT ''
            );
            CREATE TABLE IF NOT EXISTS clips (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                match_db_id INTEGER REFERENCES matches(id) ON DELETE SET NULL,
                title TEXT NOT NULL,
                file_path TEXT NOT NULL,
                start_ms INTEGER NOT NULL DEFAULT 0,
                end_ms INTEGER NOT NULL DEFAULT 0,
                created_at_ms INTEGER NOT NULL,
                file_size_bytes INTEGER NOT NULL DEFAULT 0
            );
            ",
        )?;
        // Backward-compatible migration for existing databases created before v0.4.0
        let _ = self.conn.execute(
            "ALTER TABLE matches ADD COLUMN game_id TEXT NOT NULL DEFAULT 'valorant'",
            [],
        );
        let _ = self.conn.execute(
            "ALTER TABLE matches ADD COLUMN game_name TEXT NOT NULL DEFAULT 'Valorant'",
            [],
        );
        Ok(())
    }

    pub fn insert_match(&self, m: &MatchRecord) -> Result<i64> {
        let game_id = if m.game_id.is_empty() {
            "valorant"
        } else {
            m.game_id.as_str()
        };
        let game_name = if m.game_name.is_empty() {
            "Valorant"
        } else {
            m.game_name.as_str()
        };
        self.conn.execute(
            "INSERT INTO matches (
                match_id, game_id, game_name, map_name, game_mode, agent_name, score_display, won,
                kills, deaths, assists, video_path, started_at_ms, duration_ms,
                file_size_bytes, starred, is_manual
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
            params![
                m.match_id,
                game_id,
                game_name,
                m.map_name,
                m.game_mode,
                m.agent_name,
                m.score_display,
                m.won.map(|w| if w { 1i64 } else { 0i64 }),
                m.kills,
                m.deaths,
                m.assists,
                m.video_path,
                m.started_at_ms,
                m.duration_ms,
                m.file_size_bytes as i64,
                if m.starred { 1i64 } else { 0i64 },
                if m.is_manual { 1i64 } else { 0i64 },
            ],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn update_match_summary(&self, m: &MatchRecord) -> Result<()> {
        self.conn.execute(
            "UPDATE matches SET
                match_id = ?1,
                map_name = ?2,
                game_mode = ?3,
                agent_name = ?4,
                score_display = ?5,
                won = ?6,
                kills = ?7,
                deaths = ?8,
                assists = ?9,
                video_path = ?10,
                duration_ms = ?11,
                file_size_bytes = ?12
             WHERE id = ?13",
            params![
                m.match_id,
                m.map_name,
                m.game_mode,
                m.agent_name,
                m.score_display,
                m.won.map(|w| if w { 1i64 } else { 0i64 }),
                m.kills,
                m.deaths,
                m.assists,
                m.video_path,
                m.duration_ms,
                m.file_size_bytes as i64,
                m.id,
            ],
        )?;
        Ok(())
    }

    pub fn replace_highlights(
        &self,
        match_db_id: i64,
        events: &[HighlightEventRecord],
    ) -> Result<()> {
        self.conn.execute(
            "DELETE FROM highlight_events WHERE match_db_id = ?1",
            params![match_db_id],
        )?;
        for ev in events {
            self.conn.execute(
                "INSERT INTO highlight_events (match_db_id, kind, round_num, video_offset_ms, title, detail)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    match_db_id,
                    ev.kind.as_str(),
                    ev.round_num,
                    ev.video_offset_ms,
                    ev.title,
                    ev.detail,
                ],
            )?;
        }
        Ok(())
    }

    pub fn add_highlight(&self, ev: &HighlightEventRecord) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO highlight_events (match_db_id, kind, round_num, video_offset_ms, title, detail)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                ev.match_db_id,
                ev.kind.as_str(),
                ev.round_num,
                ev.video_offset_ms,
                ev.title,
                ev.detail,
            ],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn list_matches(&self) -> Result<Vec<MatchRecord>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, match_id, game_id, game_name, map_name, game_mode, agent_name, score_display, won,
                    kills, deaths, assists, video_path, started_at_ms, duration_ms,
                    file_size_bytes, starred, is_manual
             FROM matches
             ORDER BY started_at_ms DESC",
        )?;
        let rows = stmt.query_map([], |row| {
            let won_val: Option<i64> = row.get(8)?;
            Ok(MatchRecord {
                id: row.get(0)?,
                match_id: row.get(1)?,
                game_id: row.get(2)?,
                game_name: row.get(3)?,
                map_name: row.get(4)?,
                game_mode: row.get(5)?,
                agent_name: row.get(6)?,
                score_display: row.get(7)?,
                won: won_val.map(|v| v != 0),
                kills: row.get(9)?,
                deaths: row.get(10)?,
                assists: row.get(11)?,
                video_path: row.get(12)?,
                started_at_ms: row.get(13)?,
                duration_ms: row.get(14)?,
                file_size_bytes: row.get::<_, i64>(15)?.max(0) as u64,
                starred: row.get::<_, i64>(16)? != 0,
                is_manual: row.get::<_, i64>(17)? != 0,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn list_highlights(&self, match_db_id: i64) -> Result<Vec<HighlightEventRecord>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, match_db_id, kind, round_num, video_offset_ms, title, detail
             FROM highlight_events
             WHERE match_db_id = ?1
             ORDER BY video_offset_ms ASC",
        )?;
        let rows = stmt.query_map(params![match_db_id], |row| {
            let kind_str: String = row.get(2)?;
            Ok(HighlightEventRecord {
                id: row.get(0)?,
                match_db_id: row.get(1)?,
                kind: HighlightKind::from_db(&kind_str),
                round_num: row.get(3)?,
                video_offset_ms: row.get(4)?,
                title: row.get(5)?,
                detail: row.get(6)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn update_highlight_title(&self, highlight_id: i64, title: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE highlight_events SET title = ?1 WHERE id = ?2",
            params![title, highlight_id],
        )?;
        Ok(())
    }

    pub fn set_starred(&self, match_db_id: i64, starred: bool) -> Result<()> {
        self.conn.execute(
            "UPDATE matches SET starred = ?1 WHERE id = ?2",
            params![if starred { 1i64 } else { 0i64 }, match_db_id],
        )?;
        Ok(())
    }

    pub fn delete_match(&self, match_db_id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM matches WHERE id = ?1", params![match_db_id])?;
        Ok(())
    }

    pub fn insert_clip(&self, c: &ClipRecord) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO clips (match_db_id, title, file_path, start_ms, end_ms, created_at_ms, file_size_bytes)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                c.match_db_id,
                c.title,
                c.file_path,
                c.start_ms,
                c.end_ms,
                c.created_at_ms,
                c.file_size_bytes as i64,
            ],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn list_clips(&self) -> Result<Vec<ClipRecord>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, match_db_id, title, file_path, start_ms, end_ms, created_at_ms, file_size_bytes
             FROM clips
             ORDER BY created_at_ms DESC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(ClipRecord {
                id: row.get(0)?,
                match_db_id: row.get(1)?,
                title: row.get(2)?,
                file_path: row.get(3)?,
                start_ms: row.get(4)?,
                end_ms: row.get(5)?,
                created_at_ms: row.get(6)?,
                file_size_bytes: row.get::<_, i64>(7)?.max(0) as u64,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn delete_clip(&self, clip_id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM clips WHERE id = ?1", params![clip_id])?;
        Ok(())
    }
}
