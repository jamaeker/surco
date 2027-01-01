use crate::models::SpotifyTrack;
use anyhow::{Result, ensure};
use std::fs;

pub type Lyrics = Vec<(u64, String)>;

pub fn load(track: &SpotifyTrack) -> Result<Lyrics> {
    let dir = crate::config::config_dir()?.join("lyrics");
    fs::create_dir_all(&dir)?;
    let name = format!("{} - {}", track.artists_str(), track.name).replace(['/', '\\'], "_");
    let named = dir.join(format!("{name}.lrc"));
    let path = track
        .id
        .as_deref()
        .filter(|id| !id.is_empty() && id.bytes().all(|c| c.is_ascii_alphanumeric()))
        .map(|id| dir.join(format!("{id}.lrc")))
        .filter(|p| p.is_file())
        .unwrap_or(named);
    ensure!(
        path.is_file(),
        "{}",
        tf!("Guarda tu archivo LRC en\n{}\ny pulsa [r] para cargarlo.", "Save your LRC file to\n{}\nand press [r] to load it.", path.display())
    );
    let lines = parse(&fs::read_to_string(path)?);
    ensure!(
        !lines.is_empty(),
        t!("El archivo no contiene marcas de tiempo [mm:ss.xx].", "The file has no [mm:ss.xx] timestamps.")
    );
    Ok(lines)
}

fn timestamp(tag: &str) -> Option<u64> {
    let (minutes, rest) = tag.split_once(':')?;
    let (seconds, fraction) = rest.split_once('.').unwrap_or((rest, ""));
    let seconds = seconds.parse::<u64>().ok()?;
    if seconds >= 60 || !fraction.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let ms = fraction
        .bytes()
        .take(3)
        .zip([100, 10, 1])
        .map(|(b, m)| u64::from(b - b'0') * m)
        .sum::<u64>();
    minutes
        .parse::<u64>()
        .ok()?
        .checked_mul(60000)?
        .checked_add(seconds * 1000 + ms)
}

fn parse(text: &str) -> Lyrics {
    let mut lines = Vec::new();
    let mut offset = 0i64;
    for line in text.trim_start_matches('\u{feff}').lines() {
        let mut rest = line.trim();
        let mut tags = Vec::new();
        while let Some((tag, tail)) = rest.strip_prefix('[').and_then(|s| s.split_once(']')) {
            if let Some(ms) = timestamp(tag) {
                tags.push(ms);
            } else if let Some(value) = tag.strip_prefix("offset:") {
                offset = value.trim().parse().unwrap_or(0);
            } else {
                break;
            }
            rest = tail;
        }
        let content: String = rest.trim().chars().filter(|c| !c.is_control()).collect();
        lines.extend(tags.into_iter().map(|ms| (ms, content.clone())));
    }
    for (ms, _) in &mut lines {
        *ms = ms.saturating_add_signed(offset.saturating_neg());
    }
    lines.sort_by_key(|line| line.0);
    lines
}

#[test]
fn timestamps_and_offset() {
    let lines = parse("[ar:test]\n[00:02.03][01:00.123]B\n[00:01.5]A\n[offset:+100]");
    assert_eq!(
        lines,
        vec![(1400, "A".into()), (1930, "B".into()), (60023, "B".into())]
    );
}
