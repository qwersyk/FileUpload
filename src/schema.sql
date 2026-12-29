-- Keep table and column names compatible with existing FileUpload volumes.
CREATE TABLE IF NOT EXISTS user (
    id INTEGER PRIMARY KEY,
    username TEXT NOT NULL UNIQUE,
    password_hash TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS upload_session (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    short_code TEXT UNIQUE NOT NULL,
    custom_name TEXT, color TEXT, pin_code TEXT, note TEXT,
    created_at DATETIME NOT NULL, expires_at DATETIME,
    max_size_mb INTEGER, max_files INTEGER, max_downloads INTEGER,
    download_count INTEGER NOT NULL DEFAULT 0, current_size INTEGER NOT NULL DEFAULT 0,
    is_active INTEGER NOT NULL, admin_only INTEGER NOT NULL,
    allowed_file_types TEXT, user_id INTEGER NOT NULL REFERENCES user(id),
    allow_upload INTEGER NOT NULL DEFAULT 1, allow_download INTEGER NOT NULL DEFAULT 1
);
CREATE TABLE IF NOT EXISTS upload (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    session_id INTEGER NOT NULL REFERENCES upload_session(id),
    upload_type TEXT NOT NULL CHECK(upload_type IN ('file','url','text')),
    filename TEXT, original_filename TEXT, file_size INTEGER DEFAULT 0,
    content TEXT, uploaded_at DATETIME NOT NULL, expires_at DATETIME,
    trusted INTEGER NOT NULL DEFAULT 0, download_count INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS by_owner ON upload_session(user_id, id DESC);
CREATE INDEX IF NOT EXISTS by_share ON upload(session_id, id DESC);
CREATE INDEX IF NOT EXISTS by_expiry ON upload(expires_at) WHERE expires_at IS NOT NULL;
CREATE TABLE IF NOT EXISTS star (
    share_id INTEGER PRIMARY KEY REFERENCES upload_session(id)
);
CREATE TABLE IF NOT EXISTS preferences (
    user_id INTEGER PRIMARY KEY REFERENCES user(id),
    mode TEXT NOT NULL, hours INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS event (
    id INTEGER PRIMARY KEY,
    user_id INTEGER REFERENCES user(id), kind TEXT NOT NULL, detail TEXT, share_code TEXT,
    actor TEXT, ip TEXT, created_at DATETIME NOT NULL
);
CREATE INDEX IF NOT EXISTS owner_activity ON event(user_id, id DESC);

-- Queue disk cleanup in the same transaction as the item deletion.
CREATE TABLE IF NOT EXISTS garbage (filename TEXT PRIMARY KEY, upload_id INTEGER NOT NULL);
CREATE TRIGGER IF NOT EXISTS queue_removal AFTER DELETE ON upload WHEN OLD.filename IS NOT NULL
BEGIN
    INSERT OR IGNORE INTO garbage VALUES(OLD.filename,OLD.id);
END;

CREATE TABLE IF NOT EXISTS browser (
    token_hash TEXT PRIMARY KEY, user_id INTEGER REFERENCES user(id), expires_at DATETIME NOT NULL
);
CREATE TABLE IF NOT EXISTS unlocked (
    token_hash TEXT REFERENCES browser(token_hash) ON DELETE CASCADE,
    share_id INTEGER REFERENCES upload_session(id) ON DELETE CASCADE,
    PRIMARY KEY (token_hash,share_id)
);
CREATE TABLE IF NOT EXISTS rate_limit (
    key TEXT PRIMARY KEY, window_start DATETIME NOT NULL, count INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS passkey (
    id INTEGER PRIMARY KEY,
    user_id INTEGER NOT NULL REFERENCES user(id),
    rp_id TEXT NOT NULL, label TEXT NOT NULL, credential_hash TEXT NOT NULL UNIQUE,
    credential_id BLOB NOT NULL, public_key BLOB NOT NULL, handle BLOB NOT NULL,
    counter INTEGER NOT NULL, created_at DATETIME NOT NULL, last_used_at DATETIME,
    backup_eligible INTEGER, backup_state INTEGER
);
CREATE TABLE IF NOT EXISTS key_challenge (
    token TEXT PRIMARY KEY, expires_at DATETIME NOT NULL,
    origin TEXT NOT NULL, challenge BLOB NOT NULL, account TEXT, handle BLOB, label TEXT
);

CREATE TABLE IF NOT EXISTS o_auth_client (
    id INTEGER PRIMARY KEY, client_id TEXT UNIQUE NOT NULL, client_secret_hash TEXT,
    client_name TEXT, redirect_uris TEXT NOT NULL, created_at DATETIME NOT NULL
);
CREATE TABLE IF NOT EXISTS o_auth_code (
    code_hash TEXT PRIMARY KEY, client_id TEXT NOT NULL, user_id INTEGER NOT NULL REFERENCES user(id),
    redirect_uri TEXT NOT NULL, scope TEXT NOT NULL, code_challenge TEXT NOT NULL,
    resource TEXT, expires_at DATETIME NOT NULL
);
CREATE TABLE IF NOT EXISTS api_token (
    id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL REFERENCES user(id),
    kind TEXT NOT NULL, name TEXT, client_id TEXT, token_hash TEXT UNIQUE NOT NULL,
    refresh_hash TEXT UNIQUE, scope TEXT NOT NULL, resource TEXT,
    created_at DATETIME NOT NULL, expires_at DATETIME, refresh_expires_at DATETIME, last_used_at DATETIME
);
CREATE INDEX IF NOT EXISTS ix_api_token_user_id ON api_token(user_id);
CREATE TABLE IF NOT EXISTS consent (
    ticket TEXT PRIMARY KEY, session TEXT NOT NULL REFERENCES browser(token_hash) ON DELETE CASCADE,
    request TEXT NOT NULL, expires_at DATETIME NOT NULL
);
