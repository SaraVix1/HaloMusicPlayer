//! Shared helpers for MusicBrainz requests and for comparing names
//! (composer photos use them).

use std::sync::Mutex;

/// Fold a name for comparison: lowercase, common Latin accents removed, and
/// everything but letters and digits dropped ("A.R. Rahman" → "arrahman").
pub fn name_key(name: &str) -> String {
    const FOLD: [(&str, char); 7] = [
        ("àáâãäåāăą", 'a'),
        ("çćč", 'c'),
        ("èéêëēėęě", 'e'),
        ("ìíîïīį", 'i'),
        ("ñńň", 'n'),
        ("òóôõöøō", 'o'),
        ("ùúûüūů", 'u'),
    ];
    name.chars()
        .flat_map(char::to_lowercase)
        .map(|c| FOLD.iter().find(|(set, _)| set.contains(c)).map_or(c, |(_, to)| *to))
        .filter(|c| c.is_alphanumeric())
        .collect()
}

fn levenshtein(a: &[char], b: &[char]) -> usize {
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut cur = vec![i + 1; b.len() + 1];
        for (j, cb) in b.iter().enumerate() {
            cur[j + 1] = (prev[j] + usize::from(ca != cb)).min(prev[j + 1] + 1).min(cur[j] + 1);
        }
        prev = cur;
    }
    prev[b.len()]
}

/// 0..=1: how alike two names look once folded (1 = same spelling apart from
/// dots, spaces, case and accents).
pub fn similarity(a: &str, b: &str) -> f32 {
    let (a, b): (Vec<char>, Vec<char>) = (name_key(a).chars().collect(), name_key(b).chars().collect());
    let longest = a.len().max(b.len());
    if longest == 0 {
        return 0.0;
    }
    1.0 - levenshtein(&a, &b) as f32 / longest as f32
}

/// MusicBrainz allows one request per second per client.
const MB_GAP: std::time::Duration = std::time::Duration::from_millis(1100);

pub(crate) fn user_agent() -> String {
    format!("HaloMusicPlayer/{} ( https://github.com/SaraVix1/HaloMusicPlayer )", env!("CARGO_PKG_VERSION"))
}

/// Wait so MusicBrainz requests are at least `MB_GAP` apart (process-wide).
pub(crate) fn mb_rate_limit() {
    static LAST: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(t) = *last {
        let since = t.elapsed();
        if since < MB_GAP {
            std::thread::sleep(MB_GAP - since);
        }
    }
    *last = Some(std::time::Instant::now());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_keys_and_similarity() {
        assert_eq!(name_key("A.R. Rahman"), "arrahman");
        assert_eq!(name_key("A. R.  Rahman"), name_key("AR rahman"));
        assert_eq!(name_key("Beyoncé"), "beyonce");
        assert_eq!(similarity("A.R. Rahman", "AR Rahman"), 1.0);
        assert!(similarity("Shahul Hameed", "Sahul Hameed") >= 0.8);
        assert!(similarity("Ilaiyaraaja", "Deva") < 0.8);
        assert_eq!(similarity("", "..."), 0.0);
    }
}
