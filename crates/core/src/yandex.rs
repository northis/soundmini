//! Yandex Music API client (public API, token auth).

use crate::covers::sha256_hex;
use crate::md5::md5_hex;
use anyhow::{anyhow, bail, Context, Result};
use reqwest::Client;
use serde::Deserialize;
use serde_json::Value;

pub const API: &str = "https://api.music.yandex.net";
const CLIENT_NAME: &str = "YandexMusicAndroid/24023621";
const SIGN_SALT: &str = "XGRlBW9FXlekgbPrRHuSiA";

pub fn parse_playlist_url(url: &str) -> Result<(String, i64)> {
    let path = url.split('?').next().unwrap_or(url);
    let mut owner: Option<String> = None;
    let mut kind: Option<i64> = None;
    let segs: Vec<&str> = path.split('/').collect();
    for i in 0..segs.len() {
        if segs[i] == "playlists" && i + 1 < segs.len() {
            if let Ok(k) = segs[i + 1].parse::<i64>() {
                kind = Some(k);
            }
            if i >= 1 {
                owner = Some(segs[i - 1].to_string());
            }
        }
    }
    match (owner, kind) {
        (Some(o), Some(k)) => Ok((o, k)),
        _ => bail!("Cannot parse playlist URL: {url}"),
    }
}

fn flex_i64<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<i64, D::Error> {
    match Value::deserialize(deserializer)? {
        Value::Number(n) => Ok(n
            .as_i64()
            .or_else(|| n.as_f64().map(|f| f as i64))
            .unwrap_or(0)),
        Value::String(s) => Ok(s.parse().unwrap_or(0)),
        _ => Ok(0),
    }
}

fn flex_opt_i64<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<i64>, D::Error> {
    match Option::<Value>::deserialize(deserializer)? {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(n)) => Ok(n.as_i64().or_else(|| n.as_f64().map(|f| f as i64))),
        Some(Value::String(s)) => Ok(s.parse().ok()),
        _ => Ok(None),
    }
}

fn flex_opt_bool<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<bool>, D::Error> {
    match Option::<Value>::deserialize(deserializer)? {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(b)),
        Some(Value::Number(n)) => Ok(Some(n.as_i64().unwrap_or(0) != 0)),
        Some(Value::String(s)) => Ok(Some(s == "true" || s == "1")),
        _ => Ok(None),
    }
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct Artist {
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct Album {
    #[serde(default, deserialize_with = "flex_i64")]
    pub id: i64,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default, deserialize_with = "flex_opt_i64")]
    pub year: Option<i64>,
    #[serde(default)]
    pub release_date: Option<String>,
    #[serde(default)]
    pub artists: Vec<Artist>,
    #[serde(default)]
    pub genre: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct LyricsInfo {
    #[serde(
        default,
        rename = "hasAvailableTextLyrics",
        deserialize_with = "flex_opt_bool"
    )]
    pub has_available_text_lyrics: Option<bool>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct Track {
    #[serde(default, deserialize_with = "flex_i64")]
    pub id: i64,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub artists: Vec<Artist>,
    #[serde(default)]
    pub albums: Vec<Album>,
    #[serde(default, deserialize_with = "flex_opt_i64")]
    pub duration_ms: Option<i64>,
    #[serde(default, rename = "coverUri")]
    pub cover_uri: Option<String>,
    #[serde(default, rename = "lyricsInfo")]
    pub lyrics_info: Option<LyricsInfo>,
    #[serde(default)]
    pub version: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Playlist {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub tracks: Vec<PlaylistTrack>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PlaylistTrack {
    #[serde(default, deserialize_with = "flex_i64")]
    pub id: i64,
    #[serde(default)]
    pub track: Option<Track>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DownloadInfo {
    #[serde(default)]
    pub codec: String,
    #[serde(default)]
    pub gain: bool,
    #[serde(default)]
    pub direct: bool,
    #[serde(default)]
    pub preview_duration_ms: Option<i64>,
    #[serde(default, rename = "bitrateInKbps", deserialize_with = "flex_opt_i64")]
    pub bitrate_in_kbps: Option<i64>,
    #[serde(default)]
    pub preview: Option<bool>,
    #[serde(default, alias = "downloadInfoUrl", alias = "url")]
    pub url: Option<String>,
}

impl DownloadInfo {
    pub fn bitrate(&self) -> i64 {
        self.bitrate_in_kbps.unwrap_or(0)
    }
}

pub struct YandexClient {
    token: String,
    http: Client,
    base: String,
}

impl YandexClient {
    pub fn new(token: &str) -> Result<YandexClient> {
        let http = Client::builder().user_agent(CLIENT_NAME).build()?;
        let base = std::env::var("SOUNDSAVE_YANDEX_BASE")
            .ok()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| API.to_string());
        Ok(YandexClient {
            token: token.to_string(),
            http,
            base,
        })
    }

    async fn get_json(&self, url: &str) -> Result<Value> {
        let response = self
            .http
            .get(url)
            .header("Authorization", format!("OAuth {}", self.token))
            .send()
            .await
            .with_context(|| format!("Yandex request failed: {url}"))?;
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        if !status.is_success() {
            bail!(
                "Yandex API error {status}: {}",
                text.chars().take(300).collect::<String>()
            );
        }
        serde_json::from_str(&text)
            .with_context(|| format!("Yandex response is not JSON from {url}"))
    }

    async fn result(&self, url: &str) -> Result<Value> {
        let value = self.get_json(url).await?;
        Ok(value.get("result").cloned().unwrap_or(value))
    }

    pub async fn playlist(&self, owner: &str, kind: i64) -> Result<Playlist> {
        let url = format!(
            "{}/users/{}/playlists/{}",
            self.base,
            urlencoding::encode(owner),
            kind
        );
        let value = self.result(&url).await?;
        Ok(serde_json::from_value(value)?)
    }

    pub async fn tracks(&self, ids: &[i64]) -> Result<Vec<Track>> {
        let mut out = Vec::new();
        for chunk in ids.chunks(100) {
            let list = chunk
                .iter()
                .map(|id| id.to_string())
                .collect::<Vec<_>>()
                .join(",");
            let url = format!("{}/tracks?track-ids={list}", self.base);
            let value = self.result(&url).await?;
            if let Ok(tracks) = serde_json::from_value::<Vec<Track>>(value) {
                out.extend(tracks);
            }
        }
        Ok(out)
    }

    pub async fn track_download_info(&self, track_id: i64) -> Result<Vec<DownloadInfo>> {
        let url = format!("{}/tracks/{track_id}/download-info", self.base);
        let value = self.result(&url).await?;
        Ok(serde_json::from_value(value).unwrap_or_default())
    }

    pub async fn direct_link(&self, info: &DownloadInfo) -> Result<String> {
        let Some(url) = &info.url else {
            bail!("download info has no url");
        };
        let response = self.http.get(url).send().await?;
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        if !status.is_success() {
            bail!("direct link failed {status}");
        }
        // The endpoint answers with a small XML document: <host>, <path>, <ts>, <s>.
        let field = |name: &str| -> Option<String> {
            let open = format!("<{name}>");
            let close = format!("</{name}>");
            let start = text.find(&open)? + open.len();
            let end = text[start..].find(&close)? + start;
            Some(text[start..end].trim().to_string())
        };
        let host = field("host").ok_or_else(|| anyhow!("download-info XML has no host"))?;
        let path = field("path").ok_or_else(|| anyhow!("download-info XML has no path"))?;
        let ts = field("ts").ok_or_else(|| anyhow!("download-info XML has no ts"))?;
        let sig = field("s").ok_or_else(|| anyhow!("download-info XML has no s"))?;
        let tail = &path[1..];
        let sign = md5_hex(SIGN_SALT.as_bytes(), tail.as_bytes(), sig.as_bytes());
        let _ = sha256_hex;
        Ok(format!("https://{host}/get-mp3/{sign}/{ts}{path}"))
    }

    /// Search the Yandex Music catalogue for tracks matching *text*.
    pub async fn search_tracks(&self, text: &str, limit: usize) -> Result<Vec<Track>> {
        let url = format!(
            "{}/search?text={}&type=track&page=0&nocorrect=false",
            self.base,
            urlencoding::encode(text)
        );
        let value = self.result(&url).await?;
        let list = value
            .get("tracks")
            .and_then(|t| t.get("results"))
            .and_then(|r| r.as_array())
            .cloned()
            .unwrap_or_default();
        Ok(list
            .into_iter()
            .take(limit)
            .filter_map(|v| serde_json::from_value::<Track>(v).ok())
            .collect())
    }

    pub async fn track_lyrics(&self, track_id: i64) -> Result<Option<String>> {
        let url = format!("{}/tracks/{track_id}/lyrics?format=TEXT", self.base);
        let value = self.result(&url).await.ok();
        Ok(value
            .and_then(|v| {
                v.get("lyrics")
                    .and_then(|l| l.as_str())
                    .map(|s| s.to_string())
            })
            .filter(|s| !s.is_empty()))
    }

    pub async fn cover_bytes(&self, cover_uri: &str, size: &str) -> Result<Vec<u8>> {
        let uri = cover_uri.replace("%%", size);
        let url = if uri.starts_with("http") {
            uri
        } else {
            format!("https://{uri}")
        };
        let response = self.http.get(url).send().await?;
        if !response.status().is_success() {
            bail!("cover download failed: {}", response.status());
        }
        Ok(response.bytes().await?.to_vec())
    }
}
