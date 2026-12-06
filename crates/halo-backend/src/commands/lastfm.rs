// Last.fm scrobbling support.
//
// Halo's Last.fm *application* credentials (API key + shared secret) identify
// the app, not a person. They are compiled in from the environment variables
// `HALO_LASTFM_API_KEY` / `HALO_LASTFM_API_SECRET` (GitHub Actions secrets for
// releases; export them in your shell for a local build). A build without them
// has Last.fm switched off (`configured == false`) and the Settings panel hides.
//
// Users sign in through the browser only. The resulting session key + username
// are saved in app_state and restored at startup, so the login lasts until the
// user clicks Log out (or revokes Halo on last.fm, see `invalidate_session`).

use rusqlite::Connection;
use serde::Serialize;
use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};
use crate::backend::Backend;

const API_BASE: &str = "https://ws.audioscrobbler.com/2.0/";

const KEY_SESSION_KEY: &str = "lastfm.session_key";
const KEY_USERNAME: &str = "lastfm.username";

/// app_state rows from the old "enter your own API key" / "Stay signed in"
/// settings; removed at startup.
const LEGACY_KEY_API_KEY: &str = "lastfm.api_key";
const LEGACY_KEY_API_SECRET: &str = "lastfm.api_secret";
const LEGACY_KEY_STAY_SIGNED_IN: &str = "lastfm.stay_signed_in";

/// Halo's app API key, compiled in (empty or unset = Last.fm off).
const APP_API_KEY: Option<&str> = option_env!("HALO_LASTFM_API_KEY");
/// Halo's app shared secret, compiled in alongside the key.
const APP_API_SECRET: Option<&str> = option_env!("HALO_LASTFM_API_SECRET");

/// The app credentials, or `None` when this build has none.
fn creds() -> Option<(String, String)> {
    match (APP_API_KEY.map(str::trim), APP_API_SECRET.map(str::trim)) {
        (Some(k), Some(s)) if !k.is_empty() && !s.is_empty() => Some((k.into(), s.into())),
        _ => None,
    }
}

/// Whether this build can talk to Last.fm at all.
pub fn is_available() -> bool {
    creds().is_some()
}

// ── Managed state ─────────────────────────────────────────────────────────────

pub struct LastFmState(pub Mutex<LastFmInner>);

pub struct LastFmInner {
    pub session_key: Option<String>,
    pub username: Option<String>,
    /// Token obtained from auth.getToken, kept until the user approves + we exchange it.
    pub pending_token: Option<String>,
    /// Unix timestamp when the currently-playing track started, for scrobble timestamp.
    pub track_start: Option<i64>,
    /// Track id we last sent a now-playing update for (avoids duplicate calls).
    pub now_playing_id: Option<i64>,
}

impl LastFmState {
    /// Initialise state at startup: restore the saved session (the login lasts
    /// until Log out) and drop the rows of the old API-key / "Stay signed in"
    /// settings.
    pub fn load(conn: &Connection) -> Self {
        // A session belongs to the API key it was created with. One made with a
        // user-entered key from the old settings won't work with Halo's own key.
        let legacy_key = kv_get(conn, LEGACY_KEY_API_KEY);
        let app_key = creds().map(|(k, _)| k);
        if legacy_key.is_some() && legacy_key != app_key {
            clear_stored_session(conn);
        }
        for key in [LEGACY_KEY_API_KEY, LEGACY_KEY_API_SECRET, LEGACY_KEY_STAY_SIGNED_IN] {
            kv_del(conn, key);
        }
        let (session_key, username) =
            match (kv_get(conn, KEY_SESSION_KEY), kv_get(conn, KEY_USERNAME)) {
                (Some(k), Some(u)) => (Some(k), Some(u)),
                // A key without a username (or vice versa) is unusable.
                _ => (None, None),
            };
        Self(Mutex::new(LastFmInner {
            session_key,
            username,
            pending_token: None,
            track_start: None,
            now_playing_id: None,
        }))
    }
}

// ── DB helpers ────────────────────────────────────────────────────────────────

fn kv_get(conn: &Connection, key: &str) -> Option<String> {
    conn.query_row("SELECT value FROM app_state WHERE key = ?1", [key], |r| {
        r.get::<_, String>(0)
    })
    .ok()
    .filter(|v| !v.is_empty())
}

fn kv_set(conn: &Connection, key: &str, value: &str) {
    let _ = conn.execute(
        "INSERT INTO app_state (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        [key, value],
    );
}

fn kv_del(conn: &Connection, key: &str) {
    let _ = conn.execute("DELETE FROM app_state WHERE key = ?1", [key]);
}

fn store_session(conn: &Connection, session_key: &str, username: &str) {
    kv_set(conn, KEY_SESSION_KEY, session_key);
    kv_set(conn, KEY_USERNAME, username);
}

fn clear_stored_session(conn: &Connection) {
    kv_del(conn, KEY_SESSION_KEY);
    kv_del(conn, KEY_USERNAME);
}

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

// ── API helpers ───────────────────────────────────────────────────────────────

/// Build the api_sig: sort all params (excluding "format"), concatenate
/// key+value pairs, append the shared secret, MD5-hash the result.
fn sign(params: &BTreeMap<&str, String>, secret: &str) -> String {
    let mut s = String::new();
    for (k, v) in params {
        if *k != "format" {
            s.push_str(k);
            s.push_str(v);
        }
    }
    s.push_str(secret);
    format!("{:x}", md5::compute(s.as_bytes()))
}

fn api_get(params: BTreeMap<&str, String>, secret: &str) -> Result<serde_json::Value, String> {
    let sig = sign(&params, secret);
    let mut parts: Vec<String> = params
        .iter()
        .map(|(k, v)| format!("{}={}", k, urlencoding::encode(v)))
        .collect();
    parts.push(format!("api_sig={}", sig));
    parts.push("format=json".into());
    let url = format!("{}?{}", API_BASE, parts.join("&"));
    read_reply(ureq::get(&url).call())
}

fn api_post(params: BTreeMap<&str, String>, secret: &str) -> Result<serde_json::Value, String> {
    let sig = sign(&params, secret);
    let mut form: Vec<(String, String)> = params
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
    form.push(("api_sig".into(), sig));
    form.push(("format".into(), "json".into()));
    let form_refs: Vec<(&str, &str)> =
        form.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    read_reply(ureq::post(API_BASE).send_form(&form_refs))
}

/// Turn a Last.fm reply into JSON or a readable error. Last.fm answers API
/// errors (e.g. 9 = invalid session) with an HTTP 4xx *and* a JSON body, so
/// read the body either way. Network failures get a plain message — ureq's own
/// text includes the request URL, API key and all.
fn read_reply(reply: Result<ureq::Response, ureq::Error>) -> Result<serde_json::Value, String> {
    let resp = match reply {
        Ok(r) => r,
        Err(ureq::Error::Status(code, r)) => {
            let json: serde_json::Value =
                r.into_json().map_err(|_| format!("Last.fm answered with HTTP {code}."))?;
            check_error(&json)?;
            return Err(format!("Last.fm answered with HTTP {code}."));
        }
        Err(ureq::Error::Transport(_)) => {
            return Err("Couldn't reach Last.fm. Check your internet connection.".into())
        }
    };
    let json: serde_json::Value = resp
        .into_json()
        .map_err(|_| "Last.fm sent a reply Halo couldn't read.".to_string())?;
    check_error(&json)?;
    Ok(json)
}

fn check_error(json: &serde_json::Value) -> Result<(), String> {
    if let Some(code) = json.get("error") {
        let msg = json
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("unknown error");
        return Err(format!("Last.fm error {}: {}", code, msg));
    }
    Ok(())
}

/// Last.fm error 9 = "Invalid session key - Please re-authenticate" (e.g. the
/// user revoked Halo's access on last.fm).
fn is_invalid_session(err: &str) -> bool {
    err.starts_with("Last.fm error 9:")
}

/// Drop a session Last.fm has rejected, in memory and in the DB, so the UI
/// shows disconnected instead of failing silently forever. Only clears if the
/// session is still `sk` — the user may have re-authenticated in the meantime.
fn invalidate_session(app: &Backend, sk: &str) {
    if let Some(lastfm) = app.try_state::<LastFmState>() {
        if let Ok(mut guard) = lastfm.0.lock() {
            if guard.session_key.as_deref() != Some(sk) {
                return;
            }
            guard.session_key = None;
            guard.username = None;
        }
    }
    if let Some(db) = app.try_state::<Mutex<Connection>>() {
        if let Ok(conn) = db.lock() {
            clear_stored_session(&conn);
        }
    }
}

// ── Track metadata fetched from DB ────────────────────────────────────────────

struct TrackMeta {
    title: String,
    artist: String,
    album: Option<String>,
    duration_ms: Option<i64>,
}

fn fetch_meta(conn: &Connection, track_id: i64) -> Option<TrackMeta> {
    let row: Option<(Option<String>, Option<String>, Option<i64>)> = conn
        .query_row(
            "SELECT title, album_name, duration_ms FROM tracks WHERE id = ?1 AND kind IN ('music', 'temp')",
            [track_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .ok();
    let (title, album, duration_ms) = row?;
    let title = title.unwrap_or_else(|| "Unknown".into());

    let artist: Option<String> = conn
        .query_row(
            "SELECT a.name FROM track_artists ta
             JOIN artists a ON a.id = ta.artist_id
             WHERE ta.track_id = ?1
             ORDER BY a.name COLLATE NOCASE LIMIT 1",
            [track_id],
            |r| r.get(0),
        )
        .ok();
    let artist = artist.unwrap_or_else(|| "Unknown".into());

    Some(TrackMeta { title, artist, album, duration_ms })
}

// ── Offline scrobble queue ────────────────────────────────────────────────────

fn queue_push(conn: &Connection, meta: &TrackMeta, timestamp: i64) {
    let _ = conn.execute(
        "INSERT INTO lastfm_scrobble_queue (title, artist, album, timestamp)
         VALUES (?1, ?2, ?3, ?4)",
        rusqlite::params![meta.title, meta.artist, meta.album, timestamp],
    );
}

fn flush_queue(conn: &Connection, api_key: &str, api_secret: &str, sk: &str) {
    let rows: Vec<(i64, String, String, Option<String>, i64)> = conn
        .prepare(
            "SELECT id, title, artist, album, timestamp
             FROM lastfm_scrobble_queue
             ORDER BY timestamp ASC LIMIT 50",
        )
        .and_then(|mut s| {
            s.query_map([], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })
            .and_then(|rows| rows.collect::<Result<Vec<_>, _>>())
        })
        .unwrap_or_default();

    for (id, title, artist, album, ts) in rows {
        let mut params: BTreeMap<&str, String> = BTreeMap::new();
        params.insert("method", "track.scrobble".into());
        params.insert("api_key", api_key.into());
        params.insert("sk", sk.into());
        params.insert("track[0]", title);
        params.insert("artist[0]", artist);
        params.insert("timestamp[0]", ts.to_string());
        if let Some(al) = album {
            params.insert("album[0]", al);
        }
        let result = api_post(params, api_secret);
        if result.is_ok() {
            let _ = conn.execute("DELETE FROM lastfm_scrobble_queue WHERE id = ?1", [id]);
        } else if result.as_ref().is_err_and(|e| is_invalid_session(e)) {
            // Session rejected — keep the rest queued for the next sign-in.
            break;
        } else {
            // Increment attempt counter; give up after 5 failures.
            let _ = conn.execute(
                "UPDATE lastfm_scrobble_queue SET attempts = attempts + 1 WHERE id = ?1",
                [id],
            );
            let _ = conn.execute(
                "DELETE FROM lastfm_scrobble_queue WHERE id = ?1 AND attempts >= 5",
                [id],
            );
        }
    }
}

// ── Public hooks (called from player / ticker) ────────────────────────────────

/// Called by the ticker when the playing track changes.
/// Sends a "now playing" update to Last.fm and records the start time.
pub fn on_track_start(app: &Backend, track_id: i64) {
    let lastfm = match app.try_state::<LastFmState>() {
        Some(s) => s,
        None => return,
    };
    // Snapshot creds + session under lock; bail if not configured/connected.
    let (api_key, api_secret, sk, already_sent) = {
        let guard = match lastfm.0.lock() {
            Ok(g) => g,
            Err(_) => return,
        };
        let Some((api_key, api_secret)) = creds() else { return };
        let Some(sk) = guard.session_key.clone() else { return };
        (api_key, api_secret, sk, guard.now_playing_id == Some(track_id))
    };
    if already_sent {
        return;
    }
    let db = match app.try_state::<Mutex<Connection>>() {
        Some(s) => s,
        None => return,
    };
    let meta = {
        let conn = match db.lock() {
            Ok(c) => c,
            Err(_) => return,
        };
        fetch_meta(&conn, track_id)
    };
    let Some(meta) = meta else { return };
    let start = now_unix();
    if let Ok(mut guard) = lastfm.0.lock() {
        guard.track_start = Some(start);
        guard.now_playing_id = Some(track_id);
    }
    let title = meta.title.clone();
    let artist = meta.artist.clone();
    let album = meta.album.clone();
    let app = app.clone();
    std::thread::spawn(move || {
        let mut params: BTreeMap<&str, String> = BTreeMap::new();
        params.insert("method", "track.updateNowPlaying".into());
        params.insert("api_key", api_key);
        params.insert("sk", sk.clone());
        params.insert("track", title);
        params.insert("artist", artist);
        if let Some(al) = album {
            params.insert("album", al);
        }
        if let Err(e) = api_post(params, &api_secret) {
            if is_invalid_session(&e) {
                invalidate_session(&app, &sk);
            }
        }
    });
}

/// Called when a track finishes (naturally or via skip after the scrobble
/// threshold). Scrobbles the track and flushes the offline queue. The caller is
/// responsible for the play-threshold check (see `should_scrobble`).
pub fn on_track_scrobble(app: &Backend, track_id: i64) {
    let lastfm = match app.try_state::<LastFmState>() {
        Some(s) => s,
        None => return,
    };
    // The user may not be connected yet — in that case we still want to queue
    // the scrobble offline, so we read the session under the lock.
    let (app_creds, sk, track_start) = {
        let guard = match lastfm.0.lock() {
            Ok(g) => g,
            Err(_) => return,
        };
        (creds(), guard.session_key.clone(), guard.track_start)
    };
    let db = match app.try_state::<Mutex<Connection>>() {
        Some(s) => s,
        None => return,
    };
    let meta = {
        let conn = match db.lock() {
            Ok(c) => c,
            Err(_) => return,
        };
        fetch_meta(&conn, track_id)
    };
    let Some(meta) = meta else { return };
    // Last.fm rule: don't scrobble tracks shorter than 30 seconds.
    if meta.duration_ms.map(|d| d < 30_000).unwrap_or(false) {
        return;
    }
    let timestamp = track_start.unwrap_or_else(now_unix);
    let title = meta.title.clone();
    let artist = meta.artist.clone();
    let album = meta.album.clone();
    let app = app.clone();
    std::thread::spawn(move || {
        let db_arc = app.try_state::<Mutex<Connection>>();
        // Only attempt a live scrobble when both credentials and a session exist.
        if let (Some((api_key, api_secret)), Some(sk)) = (app_creds, sk) {
            let mut params: BTreeMap<&str, String> = BTreeMap::new();
            params.insert("method", "track.scrobble".into());
            params.insert("api_key", api_key.clone());
            params.insert("sk", sk.clone());
            params.insert("track[0]", title.clone());
            params.insert("artist[0]", artist.clone());
            params.insert("timestamp[0]", timestamp.to_string());
            if let Some(ref al) = album {
                params.insert("album[0]", al.clone());
            }
            match api_post(params, &api_secret) {
                Ok(_) => {
                    if let Some(db) = db_arc {
                        if let Ok(conn) = db.lock() {
                            flush_queue(&conn, &api_key, &api_secret, &sk);
                        }
                    }
                }
                Err(e) => {
                    if let Some(db) = db_arc {
                        if let Ok(conn) = db.lock() {
                            queue_push(&conn, &TrackMeta { title, artist, album, duration_ms: None }, timestamp);
                        }
                    }
                    // After the DB lock above is released — invalidate_session locks it too.
                    if is_invalid_session(&e) {
                        invalidate_session(&app, &sk);
                    }
                }
            }
        } else {
            // Not configured/connected — queue for when they connect later.
            if let Some(db) = db_arc {
                if let Ok(conn) = db.lock() {
                    queue_push(&conn, &TrackMeta { title, artist, album, duration_ms: None }, timestamp);
                }
            }
        }
    });
}

// ── Commands ──────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize)]
pub struct LastFmStatus {
    pub connected: bool,
    pub username: Option<String>,
    pub pending: bool,
    /// This build has Halo's Last.fm API key (otherwise the panel hides).
    pub configured: bool,
}

pub fn lastfm_get_status(lastfm: &LastFmState) -> LastFmStatus {
    let guard = lastfm.0.lock().unwrap();
    LastFmStatus {
        connected: guard.session_key.is_some(),
        username: guard.username.clone(),
        pending: guard.pending_token.is_some(),
        configured: is_available(),
    }
}

const NOT_AVAILABLE: &str = "Last.fm isn't available in this build of Halo.";

/// Step 1 of auth: get a token from Last.fm and return the auth URL for the user to visit.
pub fn lastfm_start_auth(lastfm: &LastFmState) -> Result<String, String> {
    let (api_key, api_secret) = creds().ok_or(NOT_AVAILABLE)?;
    let mut params: BTreeMap<&str, String> = BTreeMap::new();
    params.insert("method", "auth.getToken".into());
    params.insert("api_key", api_key.clone());
    let json = api_get(params, &api_secret)?;
    let token = json["token"]
        .as_str()
        .ok_or("No token in response")?
        .to_string();
    let auth_url = format!(
        "https://www.last.fm/api/auth/?api_key={}&token={}",
        api_key, token
    );
    if let Ok(mut guard) = lastfm.0.lock() {
        guard.pending_token = Some(token);
    }
    Ok(auth_url)
}

/// Step 2 of auth: exchange the approved token for a session key.
pub fn lastfm_complete_auth(
    app: Backend,
    lastfm: &LastFmState,
) -> Result<String, String> {
    let (api_key, api_secret, token) = {
        let guard = lastfm.0.lock().map_err(|e| e.to_string())?;
        let (api_key, api_secret) = creds().ok_or(NOT_AVAILABLE)?;
        let token = guard
            .pending_token
            .clone()
            .ok_or("No pending token — call lastfm_start_auth first")?;
        (api_key, api_secret, token)
    };
    let mut params: BTreeMap<&str, String> = BTreeMap::new();
    params.insert("method", "auth.getSession".into());
    params.insert("api_key", api_key);
    params.insert("token", token);
    let json = api_get(params, &api_secret)?;
    let session = json["session"]
        .as_object()
        .ok_or("No session in response")?;
    let sk = session["key"].as_str().ok_or("No key in session")?.to_string();
    let name = session["name"]
        .as_str()
        .ok_or("No name in session")?
        .to_string();
    {
        // Saved so the login lasts across restarts until Log out.
        let db = app.state::<Mutex<Connection>>();
        let conn = db.lock().map_err(|e| e.to_string())?;
        store_session(&conn, &sk, &name);
    }
    {
        let mut guard = lastfm.0.lock().map_err(|e| e.to_string())?;
        guard.session_key = Some(sk);
        guard.username = Some(name.clone());
        guard.pending_token = None;
    }
    Ok(name)
}

pub fn lastfm_logout(app: Backend, lastfm: &LastFmState) -> Result<(), String> {
    {
        let mut guard = lastfm.0.lock().map_err(|e| e.to_string())?;
        guard.session_key = None;
        guard.username = None;
        guard.pending_token = None;
    }
    let db = app.state::<Mutex<Connection>>();
    let conn = db.lock().map_err(|e| e.to_string())?;
    clear_stored_session(&conn);
    Ok(())
}

/// Love or unlove a track on Last.fm. Requires credentials + an active session.
pub fn lastfm_love(
    app: Backend,
    lastfm: &LastFmState,
    track_id: i64,
    love: bool,
) -> Result<(), String> {
    let (api_key, api_secret, sk) = {
        let guard = lastfm.0.lock().map_err(|e| e.to_string())?;
        let (api_key, api_secret) = creds().ok_or(NOT_AVAILABLE)?;
        let sk = guard
            .session_key
            .clone()
            .ok_or("Not connected to Last.fm.")?;
        (api_key, api_secret, sk)
    };
    let db = app.state::<Mutex<Connection>>();
    let meta = {
        let conn = db.lock().map_err(|e| e.to_string())?;
        fetch_meta(&conn, track_id).ok_or("Track not found.")?
    };
    let mut params: BTreeMap<&str, String> = BTreeMap::new();
    params.insert("method", if love { "track.love".into() } else { "track.unlove".into() });
    params.insert("api_key", api_key);
    params.insert("sk", sk.clone());
    params.insert("track", meta.title);
    params.insert("artist", meta.artist);
    if let Err(e) = api_post(params, &api_secret) {
        if is_invalid_session(&e) {
            invalidate_session(&app, &sk);
            return Err("Last.fm session expired — please reconnect.".into());
        }
        return Err(e);
    }
    Ok(())
}

/// Whether the given track is currently loved on the connected Last.fm account.
/// Returns false when not connected or on any API error (best-effort).
pub fn lastfm_is_loved(
    app: Backend,
    lastfm: &LastFmState,
    track_id: i64,
) -> Result<bool, String> {
    let (api_key, api_secret, username) = {
        let guard = lastfm.0.lock().map_err(|e| e.to_string())?;
        let Some((api_key, api_secret)) = creds() else { return Ok(false) };
        match guard.username.clone() {
            Some(u) => (api_key, api_secret, u),
            None => return Ok(false),
        }
    };
    let db = app.state::<Mutex<Connection>>();
    let meta = {
        let conn = db.lock().map_err(|e| e.to_string())?;
        match fetch_meta(&conn, track_id) {
            Some(m) => m,
            None => return Ok(false),
        }
    };
    let mut params: BTreeMap<&str, String> = BTreeMap::new();
    params.insert("method", "track.getInfo".into());
    params.insert("api_key", api_key);
    params.insert("username", username);
    params.insert("track", meta.title);
    params.insert("artist", meta.artist);
    match api_get(params, &api_secret) {
        Ok(json) => Ok(json["track"]["userloved"].as_str() == Some("1")),
        Err(_) => Ok(false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrations::run(&conn).unwrap();
        conn
    }

    fn session(state: &LastFmState) -> (Option<String>, Option<String>) {
        let g = state.0.lock().unwrap();
        (g.session_key.clone(), g.username.clone())
    }

    #[test]
    fn saved_login_is_restored_at_startup() {
        let conn = db();
        store_session(&conn, "sk-1", "alice");
        let state = LastFmState::load(&conn);
        assert_eq!(session(&state), (Some("sk-1".into()), Some("alice".into())));
        // Still saved for the next start.
        let again = LastFmState::load(&conn);
        assert_eq!(session(&again), (Some("sk-1".into()), Some("alice".into())));
    }

    #[test]
    fn log_out_forgets_the_saved_login() {
        let conn = db();
        store_session(&conn, "sk-1", "alice");
        clear_stored_session(&conn);
        assert_eq!(session(&LastFmState::load(&conn)), (None, None));
    }

    #[test]
    fn half_a_saved_login_counts_as_signed_out() {
        let conn = db();
        kv_set(&conn, KEY_SESSION_KEY, "sk-1");
        assert_eq!(session(&LastFmState::load(&conn)), (None, None));
    }

    #[test]
    fn old_stay_signed_in_setting_no_longer_matters() {
        let conn = db();
        store_session(&conn, "sk-1", "alice");
        kv_set(&conn, LEGACY_KEY_STAY_SIGNED_IN, "false");
        assert_eq!(session(&LastFmState::load(&conn)), (Some("sk-1".into()), Some("alice".into())));
        assert_eq!(kv_get(&conn, LEGACY_KEY_STAY_SIGNED_IN), None);
    }

    #[test]
    fn login_made_with_a_user_entered_key_is_dropped() {
        let conn = db();
        store_session(&conn, "sk-old", "alice");
        kv_set(&conn, LEGACY_KEY_API_KEY, "a-key-the-user-typed-in");
        kv_set(&conn, LEGACY_KEY_API_SECRET, "its-secret");
        assert_eq!(session(&LastFmState::load(&conn)), (None, None));
        assert_eq!(kv_get(&conn, LEGACY_KEY_API_KEY), None);
        assert_eq!(kv_get(&conn, LEGACY_KEY_API_SECRET), None);
        assert_eq!(kv_get(&conn, KEY_SESSION_KEY), None);
    }
}
