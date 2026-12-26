use anyhow::Result;
use app_config::Database;
use std::path::{Path, PathBuf};

pub fn total_recordings_bytes(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut sum = 0u64;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            sum = sum.saturating_add(total_recordings_bytes(&p));
        } else if let Ok(meta) = entry.metadata() {
            sum = sum.saturating_add(meta.len());
        }
    }
    sum
}

pub fn enforce_storage_quota(db: &Database, max_storage_gb: f32) -> Result<Vec<PathBuf>> {
    let limit_bytes = ((max_storage_gb.max(1.0) as f64) * 1024.0 * 1024.0 * 1024.0) as u64;
    enforce_storage_quota_bytes(db, limit_bytes)
}

pub fn enforce_storage_quota_bytes(db: &Database, limit_bytes: u64) -> Result<Vec<PathBuf>> {
    let mut matches = db.list_matches()?;
    let mut current_total: u64 = matches
        .iter()
        .map(|m| file_size_or_recorded(Path::new(&m.video_path), m.file_size_bytes))
        .sum();

    if current_total <= limit_bytes {
        return Ok(Vec::new());
    }

    // Oldest matches sit at the end because list_matches sorts newest-first.
    matches.reverse();
    let mut deleted = Vec::new();
    for m in matches {
        if current_total <= limit_bytes {
            break;
        }
        if m.starred {
            continue;
        }
        let path = PathBuf::from(&m.video_path);
        let size = file_size_or_recorded(&path, m.file_size_bytes);
        if path.exists() {
            let _ = std::fs::remove_file(&path);
            // Clean up empty game subfolder (std::fs::remove_dir only succeeds when empty).
            if let Some(parent) = path.parent()
                && parent.file_name().is_some_and(|n| n != "Upscale")
            {
                let _ = std::fs::remove_dir(parent);
            }
        }
        db.delete_match(m.id)?;
        current_total = current_total.saturating_sub(size);
        deleted.push(path);
    }

    Ok(deleted)
}

fn file_size_or_recorded(path: &Path, recorded: u64) -> u64 {
    std::fs::metadata(path).map(|m| m.len()).unwrap_or(recorded)
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_config::MatchRecord;

    #[test]
    fn quota_deletes_oldest_unstarred_first() {
        let db = Database::open_in_memory().unwrap();
        let temp_dir = std::env::temp_dir().join(format!("upscale-quota-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp_dir);
        std::fs::create_dir_all(&temp_dir).unwrap();

        let p_old_starred = temp_dir.join("old_star.mkv");
        let p_old_free = temp_dir.join("old_free.mkv");
        let p_new_free = temp_dir.join("new_free.mkv");
        std::fs::write(&p_old_starred, vec![1u8; 600]).unwrap();
        std::fs::write(&p_old_free, vec![2u8; 600]).unwrap();
        std::fs::write(&p_new_free, vec![3u8; 600]).unwrap();

        db.insert_match(&MatchRecord {
            id: 0,
            match_id: "m1".into(),
            game_id: "valorant".into(),
            game_name: "Valorant".into(),
            map_name: "Ascent".into(),
            game_mode: "Competitive".into(),
            agent_name: "Jett".into(),
            score_display: "13-10".into(),
            won: Some(true),
            kills: 20,
            deaths: 10,
            assists: 5,
            video_path: p_old_starred.to_string_lossy().to_string(),
            started_at_ms: 100,
            duration_ms: 1000,
            file_size_bytes: 600,
            starred: true,
            is_manual: false,
        })
        .unwrap();

        db.insert_match(&MatchRecord {
            id: 0,
            match_id: "m2".into(),
            game_id: "valorant".into(),
            game_name: "Valorant".into(),
            map_name: "Bind".into(),
            game_mode: "Competitive".into(),
            agent_name: "Reyna".into(),
            score_display: "10-13".into(),
            won: Some(false),
            kills: 15,
            deaths: 15,
            assists: 2,
            video_path: p_old_free.to_string_lossy().to_string(),
            started_at_ms: 200,
            duration_ms: 1000,
            file_size_bytes: 600,
            starred: false,
            is_manual: false,
        })
        .unwrap();

        db.insert_match(&MatchRecord {
            id: 0,
            match_id: "m3".into(),
            game_id: "valorant".into(),
            game_name: "Valorant".into(),
            map_name: "Haven".into(),
            game_mode: "Swiftplay".into(),
            agent_name: "Omen".into(),
            score_display: "5-3".into(),
            won: Some(true),
            kills: 8,
            deaths: 4,
            assists: 4,
            video_path: p_new_free.to_string_lossy().to_string(),
            started_at_ms: 300,
            duration_ms: 1000,
            file_size_bytes: 600,
            starred: false,
            is_manual: false,
        })
        .unwrap();

        let removed = enforce_storage_quota_bytes(&db, 1200).unwrap();
        assert_eq!(removed, vec![p_old_free.clone()]);
        assert!(p_old_starred.exists());
        assert!(!p_old_free.exists());
        assert!(p_new_free.exists());

        let _ = std::fs::remove_dir_all(&temp_dir);
    }
}
