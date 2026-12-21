//! Caché de letras en disco y elección de la letra que se muestra: lógica
//! pura; el servicio `lyrics` de la app pone los archivos y las peticiones.

use crate::lrc::{parse_lrc, LyricLine, Lyrics};
use crate::lrclib::{timing_fits, LrclibRecord, MIN_LINES};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

/// Misses are re-checked after 3 days (LRCLIB grows every day).
pub const NEGATIVE_TTL_S: i64 = 3 * 24 * 3600;
/// Plain-only hits are re-checked after 30 days in case synced lyrics appeared.
pub const PLAIN_TTL_S: i64 = 30 * 24 * 3600;

/// One file in the lyrics cache.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CacheEntry {
    /// Format version.
    #[serde(default)]
    pub v: u32,
    /// The lookup that wrote it ([`CacheEntry::LOOKUP`]); 0 in files from
    /// before it was recorded.
    #[serde(default)]
    pub lookup: u32,
    /// Unix seconds when LRCLIB was asked.
    pub fetched_at: i64,
    /// The matched record; `None` records a miss.
    #[serde(default)]
    pub record: Option<LrclibRecord>,
}

impl CacheEntry {
    pub const VERSION: u32 = 1;
    /// Raised whenever the lookup learns to find songs it used to miss
    /// (2: subtitle tags and "Song - Artist" video titles; 3: artists
    /// joined with "y" and the search by title alone, D119), so misses
    /// from an older lookup are asked again instead of kept for 3 days.
    pub const LOOKUP: u32 = 3;

    pub fn new(record: Option<LrclibRecord>, now: i64) -> Self {
        Self {
            v: Self::VERSION,
            lookup: Self::LOOKUP,
            fetched_at: now,
            record,
        }
    }
}

/// Whether `e` can be used without asking LRCLIB again.
pub fn is_fresh(e: &CacheEntry, now: i64) -> bool {
    if let Some(r) = &e.record {
        // Synced lyrics and instrumental flags don't go stale.
        if r.has_synced() || r.instrumental {
            return true;
        }
    } else if e.lookup < CacheEntry::LOOKUP {
        // A miss from a lookup that knew fewer ways to find the song.
        return false;
    }
    let age = now - e.fetched_at;
    if age < -24 * 3600 {
        // Written "in the future": the clock was wrong; don't trust it.
        return false;
    }
    let ttl = if e.record.is_some() { PLAIN_TTL_S } else { NEGATIVE_TTL_S };
    age < ttl
}

/// Whether a record answers the lookup (lyrics or a definite "instrumental").
pub fn usable(r: &LrclibRecord) -> bool {
    r.instrumental || lyrics_from_record(r).is_some()
}

/// The lyrics to show for a record: synced when available, else plain.
/// `None` for instrumentals and records without real text (fewer than
/// `MIN_LINES` lines: a title, a lone "♪").
pub fn lyrics_from_record(r: &LrclibRecord) -> Option<Lyrics> {
    if r.instrumental {
        return None;
    }
    let synced = r.synced_lyrics.as_deref().filter(|s| !s.trim().is_empty()).map(parse_lrc);
    if let Some(l) = &synced {
        if l.synced && l.text_lines() >= MIN_LINES {
            return synced;
        }
    }
    if let Some(text) = r.plain_lyrics.as_deref().filter(|s| !s.trim().is_empty()) {
        let l = trim_blank_edges(Lyrics::plain(text));
        if l.text_lines() >= MIN_LINES {
            return Some(l);
        }
    }
    // "Synced" text without usable timestamps still reads as plain lyrics.
    synced.map(trim_blank_edges).filter(|l| l.text_lines() >= MIN_LINES)
}

/// The lyrics to show while a `playing_s`-second track plays. Synced
/// lyrics stay synced only when the record is about as long; otherwise
/// (a music video's intro, a radio edit) they would light up the wrong
/// lines, so they're shown unsynced.
pub fn lyrics_for(r: &LrclibRecord, playing_s: u32) -> Option<Lyrics> {
    let l = lyrics_from_record(r)?;
    if !l.synced || timing_fits(r.duration, playing_s) {
        return Some(l);
    }
    if let Some(text) = r.plain_lyrics.as_deref() {
        let plain = trim_blank_edges(Lyrics::plain(text));
        if plain.text_lines() >= MIN_LINES {
            return Some(plain);
        }
    }
    let lines = l.lines.into_iter().map(|x| LyricLine { time_s: 0.0, text: x.text }).collect();
    Some(trim_blank_edges(Lyrics { lines, synced: false }))
}

/// Drop blank rows at the start and end of unsynced lyrics (blank rows
/// in between are stanza breaks and stay).
pub fn trim_blank_edges(mut l: Lyrics) -> Lyrics {
    if !l.synced {
        while l.lines.last().is_some_and(|x| x.text.trim().is_empty()) {
            l.lines.pop();
        }
        let lead = l.lines.iter().take_while(|x| x.text.trim().is_empty()).count();
        l.lines.drain(..lead);
    }
    l
}

/// Whole seconds for LRCLIB's duration match; 0 when unknown.
pub fn duration_secs(d: f64) -> u32 {
    if d.is_finite() && d > 0.5 {
        d.round().min(u32::MAX as f64) as u32
    } else {
        0
    }
}

/// Delay before the n-th delayed retry (0-based attempt that just failed).
pub fn retry_delay(attempt: u32) -> Duration {
    Duration::from_secs(if attempt == 0 { 30 } else { 120 })
}

/// Which cache files to delete: none while `files.len() <= max`, else the
/// oldest ones (unknown times first) down to `keep`.
pub fn prune_victims(mut files: Vec<(Option<SystemTime>, PathBuf)>, max: usize, keep: usize) -> Vec<PathBuf> {
    if files.len() <= max {
        return Vec::new();
    }
    files.sort_by_key(|(t, _)| *t);
    let excess = files.len() - keep.min(files.len());
    files.into_iter().take(excess).map(|(_, p)| p).collect()
}

/// El disyuntor de LRCLIB (O4): tras `fails` fallos seguidos del servidor o
/// de la red sin ninguna respuesta buena en medio, cuánto esperar antes de
/// la siguiente petición, sea de la canción que sea. Un fallo suelto no
/// para nada; a partir del segundo, 60 s, 2, 5 y 15 min, o lo que pida el
/// `Retry-After` del servidor si es más (con el mismo techo de 15 min).
pub fn breaker_wait(fails: u32, retry_after_s: Option<u64>) -> Option<Duration> {
    const STEPS: [u64; 4] = [60, 120, 300, 900];
    if fails < 2 {
        return None;
    }
    let step = STEPS[(fails as usize - 2).min(STEPS.len() - 1)];
    Some(Duration::from_secs(step.max(retry_after_s.unwrap_or(0)).min(900)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_breaker_opens_on_the_second_failure_and_grows() {
        assert_eq!(breaker_wait(0, None), None);
        assert_eq!(breaker_wait(1, Some(30)), None, "un fallo suelto no para");
        assert_eq!(breaker_wait(2, None), Some(Duration::from_secs(60)));
        assert_eq!(breaker_wait(3, None), Some(Duration::from_secs(120)));
        assert_eq!(breaker_wait(4, None), Some(Duration::from_secs(300)));
        assert_eq!(breaker_wait(9, None), Some(Duration::from_secs(900)));
        assert_eq!(
            breaker_wait(2, Some(400)),
            Some(Duration::from_secs(400)),
            "manda el Retry-After si es más"
        );
        assert_eq!(breaker_wait(2, Some(9999)), Some(Duration::from_secs(900)), "con techo");
    }

    // Fixtures are original placeholder text, not real lyrics.
    fn rec(synced: Option<&str>, plain: Option<&str>, instrumental: bool) -> LrclibRecord {
        LrclibRecord {
            id: 1,
            track_name: "Paper Boats".into(),
            artist_name: "The Lanterns".into(),
            album_name: None,
            duration: Some(201.0),
            instrumental,
            plain_lyrics: plain.map(Into::into),
            synced_lyrics: synced.map(Into::into),
        }
    }

    const SYNCED: &str = "[00:01.00]first row\n[00:04.50]second row\n[00:08.00]third row\n[00:12.00]fourth row\n";
    const PLAIN: &str = "first row\nsecond row\nthird row\nfourth row";

    #[test]
    fn a_record_much_longer_than_the_track_is_shown_unsynced() {
        let mut r = rec(Some(SYNCED), None, false);
        r.duration = Some(400.0);
        let l = lyrics_for(&r, 200).unwrap();
        assert!(!l.synced);
        assert_eq!(l.text_lines(), 4);
        // Con la duración correcta sigue sincronizada.
        r.duration = Some(201.0);
        assert!(lyrics_for(&r, 200).unwrap().synced);
    }

    #[test]
    fn prefers_synced_then_plain() {
        let r = rec(Some(SYNCED), Some(PLAIN), false);
        let l = lyrics_from_record(&r).unwrap();
        assert!(l.synced);
        assert_eq!(l.lines.len(), 4);
        assert!((l.lines[1].time_s - 4.5).abs() < 1e-9);

        let r = rec(None, Some("\n\nfirst row\n\nsecond row\nthird row\nfourth row\n\n"), false);
        let l = lyrics_from_record(&r).unwrap();
        assert!(!l.synced);
        let rows: Vec<&str> = l.lines.iter().map(|x| x.text.as_str()).collect();
        assert_eq!(rows, vec!["first row", "", "second row", "third row", "fourth row"]);

        // Blank or stub synced text falls back to plain.
        let r = rec(Some("   "), Some(PLAIN), false);
        assert!(!lyrics_from_record(&r).unwrap().synced);
        let r = rec(Some("[00:00.00]Paper Boats"), Some(PLAIN), false);
        assert!(!lyrics_from_record(&r).unwrap().synced);
        // "Synced" text without timestamps still shows as plain lyrics.
        let r = rec(Some(PLAIN), None, false);
        let l = lyrics_from_record(&r).unwrap();
        assert!(!l.synced);
        assert_eq!(l.lines[0].text, "first row");
    }

    #[test]
    fn instrumental_empty_and_stub_records_have_no_lyrics() {
        assert!(lyrics_from_record(&rec(Some(SYNCED), None, true)).is_none());
        assert!(usable(&rec(None, None, true)));
        assert!(lyrics_from_record(&rec(None, None, false)).is_none());
        assert!(!usable(&rec(None, Some("  \n "), false)));
        assert!(usable(&rec(None, Some(PLAIN), false)));
        // Fewer than MIN_LINES lines of text: a stub, not lyrics.
        assert!(!usable(&rec(None, Some("only row"), false)));
        assert!(!usable(&rec(Some("[00:00.00]Paper Boats"), None, false)));
    }

    #[test]
    fn synced_only_when_the_lengths_match() {
        // rec() is 201 s long.
        let r = rec(Some(SYNCED), Some(PLAIN), false);
        assert!(lyrics_for(&r, 203).unwrap().synced);
        assert!(lyrics_for(&r, 0).unwrap().synced);
        // A music video 40 s longer: the plain text, unsynced.
        let l = lyrics_for(&r, 241).unwrap();
        assert!(!l.synced);
        assert_eq!(l.lines.len(), 4);
        // Without plain text, the synced rows lose their times.
        let l = lyrics_for(&rec(Some(SYNCED), None, false), 160).unwrap();
        assert!(!l.synced);
        assert!(l.lines.iter().all(|x| x.time_s == 0.0));
        assert_eq!(l.lines[3].text, "fourth row");
    }

    #[test]
    fn freshness_rules() {
        let now = 1_800_000_000;
        let day = 24 * 3600;
        let miss = CacheEntry::new(None, now - 2 * day);
        assert!(is_fresh(&miss, now));
        let miss = CacheEntry::new(None, now - 3 * day);
        assert!(!is_fresh(&miss, now));
        let synced = CacheEntry::new(Some(rec(Some("[00:01.00]x"), None, false)), now - 900 * day);
        assert!(is_fresh(&synced, now));
        let instrumental = CacheEntry::new(Some(rec(None, None, true)), now - 900 * day);
        assert!(is_fresh(&instrumental, now));
        let plain = CacheEntry::new(Some(rec(None, Some("row"), false)), now - 10 * day);
        assert!(is_fresh(&plain, now));
        let plain = CacheEntry::new(Some(rec(None, Some("row"), false)), now - 31 * day);
        assert!(!is_fresh(&plain, now));
        // Timestamps far in the future are distrusted.
        let future = CacheEntry::new(None, now + 2 * day);
        assert!(!is_fresh(&future, now));
        // Misses from an older lookup are asked again; its hits stay.
        let old_miss = CacheEntry {
            lookup: CacheEntry::LOOKUP - 1,
            ..CacheEntry::new(None, now - day)
        };
        assert!(!is_fresh(&old_miss, now));
        let old_synced = CacheEntry {
            lookup: 0,
            ..CacheEntry::new(Some(rec(Some("[00:01.00]x"), None, false)), now - day)
        };
        assert!(is_fresh(&old_synced, now));
    }

    #[test]
    fn cache_entry_roundtrips() {
        let e = CacheEntry::new(Some(rec(Some("[00:01.00]x"), Some("x"), false)), 42);
        let json = serde_json::to_string(&e).unwrap();
        let back: CacheEntry = serde_json::from_str(&json).unwrap();
        assert_eq!(back, e);
        // Files from before the lookup was recorded read as lookup 0.
        let miss: CacheEntry = serde_json::from_str(r#"{"v":1,"fetched_at":7,"record":null}"#).unwrap();
        assert_eq!(
            miss,
            CacheEntry {
                lookup: 0,
                ..CacheEntry::new(None, 7)
            }
        );
    }

    #[test]
    fn durations_round_or_zero() {
        assert_eq!(duration_secs(201.4), 201);
        assert_eq!(duration_secs(201.5), 202);
        assert_eq!(duration_secs(0.0), 0);
        assert_eq!(duration_secs(0.4), 0);
        assert_eq!(duration_secs(-3.0), 0);
        assert_eq!(duration_secs(f64::NAN), 0);
        assert_eq!(duration_secs(f64::INFINITY), 0);
    }

    #[test]
    fn retry_backoff_grows() {
        assert!(retry_delay(1) > retry_delay(0));
    }

    #[test]
    fn prunes_oldest_first() {
        use std::time::UNIX_EPOCH;
        let at = |s: u64| Some(UNIX_EPOCH + Duration::from_secs(s));
        let files = vec![
            (at(30), PathBuf::from("c")),
            (at(10), PathBuf::from("a")),
            (None, PathBuf::from("unknown")),
            (at(20), PathBuf::from("b")),
        ];
        assert!(prune_victims(files.clone(), 4, 2).is_empty());
        assert_eq!(prune_victims(files, 3, 2), vec![PathBuf::from("unknown"), PathBuf::from("a")]);
    }
}
