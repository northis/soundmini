//! Small shared data objects.

use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct TrackQuery {
    pub artist: String,
    pub title: String,
    pub album: Option<String>,
    pub duration_s: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchStatus {
    Matched,
    Ambiguous,
    NoMatch,
    Rejected,
}

#[derive(Debug, Clone)]
pub struct Candidate {
    pub provider: String,
    pub provider_id: String,
    pub title: String,
    pub artists: Vec<String>,
    pub album: Option<String>,
    pub duration_s: Option<f64>,
    pub score: f64,
    pub artist_score: f64,
    pub title_score: f64,
    pub duration_score: f64,
    pub album_score: f64,
    pub _min_score: f64,
}

impl Candidate {
    pub fn artist(&self) -> String {
        self.artists.join(", ")
    }
}

#[derive(Debug, Clone)]
pub struct MatchResult {
    pub query: TrackQuery,
    pub status: MatchStatus,
    pub candidate: Option<Candidate>,
    pub alternatives: Vec<Candidate>,
    pub reason: String,
}

#[derive(Debug, Clone)]
pub struct LocalTrack {
    pub path: PathBuf,
    pub file_id: Option<i64>,
    pub artist: String,
    pub title: String,
    pub album: Option<String>,
    pub duration_s: Option<f64>,
    pub bitrate_kbps: Option<i64>,
    pub format: String,
}
