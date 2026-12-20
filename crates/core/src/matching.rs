//! Candidate matching for YouTube Music (score by artist, title, duration, album).

use crate::domain::{Candidate, MatchResult, MatchStatus, TrackQuery};
use crate::ytmusic::YtCandidate;

pub fn normalize(value: &str) -> String {
    let mut out = String::new();
    for ch in value.to_lowercase().chars() {
        if ch.is_alphanumeric() {
            out.push(ch);
        } else if !out.is_empty() && !out.ends_with(' ') {
            out.push(' ');
        }
    }
    out.trim().to_string()
}

fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    if a.is_empty() {
        return b.len();
    }
    if b.is_empty() {
        return a.len();
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0usize; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        cur[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cost = if ca == cb { 0 } else { 1 };
            cur[j + 1] = (prev[j + 1] + 1).min(cur[j] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

fn similarity(a: &str, b: &str) -> f64 {
    let na = normalize(a);
    let nb = normalize(b);
    if na.is_empty() || nb.is_empty() {
        return 0.0;
    }
    let dist = levenshtein(&na, &nb);
    let max = na.chars().count().max(nb.chars().count()).max(1);
    1.0 - (dist as f64 / max as f64)
}

pub fn scores(query_artist: &str, candidate_artist: &str, candidate_title: &str) -> (f64, f64) {
    let artist_score = if query_artist.is_empty() {
        0.0
    } else {
        similarity(first_artist(query_artist), candidate_artist)
    };
    let title_score = similarity(candidate_title, candidate_title);
    let _ = title_score;
    (artist_score, title_score)
}

pub fn similarity_pub(a: &str, b: &str) -> f64 {
    similarity(b, a)
}

pub fn first_artist(track_artist: &str) -> &str {
    track_artist
        .split(',')
        .next()
        .unwrap_or(track_artist)
        .trim()
}

pub fn candidate_from_yt(
    query: &TrackQuery,
    yt: &YtCandidate,
    min_score: f64,
    tolerance: f64,
) -> Candidate {
    let artist_score = if query.artist.is_empty() {
        0.0
    } else {
        similarity(first_artist(&query.artist), &yt.artist)
    };
    let title_score = similarity(&query.title, &yt.title);
    let duration_score = match (query.duration_s, yt.duration_s) {
        (Some(a), Some(b)) if a > 0.0 && b > 0.0 => {
            let diff = (a - b).abs();
            if diff <= tolerance {
                1.0
            } else {
                (1.0 - (diff - tolerance) / 30.0).max(0.0)
            }
        }
        _ => 0.5,
    };
    let album_score: f64 = 0.0;
    let score = 0.4 * artist_score + 0.4 * title_score + 0.15 * duration_score + 0.05 * album_score;
    Candidate {
        provider: "ytmusic".to_string(),
        provider_id: yt.id.clone(),
        title: yt.title.clone(),
        artists: vec![yt.artist.clone()],
        album: None,
        duration_s: yt.duration_s,
        score,
        artist_score,
        title_score,
        duration_score,
        album_score,
        _min_score: min_score,
    }
}

pub fn rank_candidates(
    query: &TrackQuery,
    candidates: &[YtCandidate],
    min_score: f64,
    tolerance: f64,
) -> MatchResult {
    let mut scored: Vec<Candidate> = candidates
        .iter()
        .map(|c| candidate_from_yt(query, c, min_score, tolerance))
        .collect();
    scored.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let Some(best) = scored.first().cloned() else {
        return MatchResult {
            query: query.clone(),
            status: MatchStatus::NoMatch,
            candidate: None,
            alternatives: vec![],
            reason: "no candidates".into(),
        };
    };
    if best.artist_score < 0.8 || best.title_score < 0.8 {
        return MatchResult {
            query: query.clone(),
            status: MatchStatus::Rejected,
            candidate: Some(best),
            alternatives: scored.iter().skip(1).take(5).cloned().collect(),
            reason: "artist or title score below 0.80".into(),
        };
    }
    if best.score < min_score {
        return MatchResult {
            query: query.clone(),
            status: MatchStatus::NoMatch,
            candidate: Some(best),
            alternatives: scored.iter().skip(1).take(5).cloned().collect(),
            reason: "score below minimum".into(),
        };
    }
    if let Some(second) = scored.get(1) {
        if best.score - second.score < 0.05 && second.score >= min_score {
            return MatchResult {
                query: query.clone(),
                status: MatchStatus::Ambiguous,
                candidate: Some(best),
                alternatives: scored.iter().skip(1).take(5).cloned().collect(),
                reason: "two candidates are within 0.05".into(),
            };
        }
    }
    MatchResult {
        query: query.clone(),
        status: MatchStatus::Matched,
        candidate: Some(best),
        alternatives: scored.iter().skip(1).take(5).cloned().collect(),
        reason: String::new(),
    }
}
