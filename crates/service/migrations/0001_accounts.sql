-- Accounts and what each person enters. Every table keyed by `account` cascades when the
-- account is deleted, so one DELETE removes everything the person stored.

CREATE TABLE account (
    id INTEGER PRIMARY KEY,
    username TEXT NOT NULL UNIQUE COLLATE NOCASE,
    -- SHA-256 of the key the browser derives from the password.
    key_hash TEXT NOT NULL,
    -- Read and replaced whole. NULL means the person never saved any.
    preferences TEXT CHECK (json_valid(preferences)),
    created_at TEXT NOT NULL
);

-- `token_hash` is the SHA-256 of the token in the cookie, so a copy of this table opens no
-- session. `expires_at` is in seconds since 1970.
CREATE TABLE session (
    token_hash TEXT PRIMARY KEY,
    account INTEGER NOT NULL REFERENCES account (id) ON DELETE CASCADE,
    expires_at INTEGER NOT NULL
);

CREATE INDEX session_by_account ON session (account);
CREATE INDEX session_by_expiry ON session (expires_at);

CREATE TRIGGER password_changed AFTER UPDATE OF key_hash ON account
BEGIN
    DELETE FROM session WHERE account = NEW.id;
END;

-- The current rating of each dish; a new rating replaces the old one. `name` is the
-- catalogue name at the time of the rating.
CREATE TABLE rating (
    account INTEGER NOT NULL REFERENCES account (id) ON DELETE CASCADE,
    recipe INTEGER NOT NULL,
    name TEXT NOT NULL,
    stars INTEGER NOT NULL CHECK (stars BETWEEN 1 AND 5),
    at TEXT NOT NULL,
    PRIMARY KEY (account, recipe)
);

-- A logged meal. `name` and the nutrients are a snapshot of the catalogue dish scaled to
-- the grams eaten.
CREATE TABLE meal (
    id TEXT PRIMARY KEY DEFAULT (lower(hex(randomblob(16)))),
    account INTEGER NOT NULL REFERENCES account (id) ON DELETE CASCADE,
    day TEXT NOT NULL,
    name TEXT NOT NULL,
    recipe INTEGER NOT NULL,
    grams REAL NOT NULL,
    kcal REAL NOT NULL,
    protein REAL NOT NULL,
    carbohydrates REAL NOT NULL,
    fat REAL NOT NULL,
    at TEXT NOT NULL
);

CREATE INDEX meal_by_day ON meal (account, day);

-- Append-only log of every interaction with a dish. `value` is the stars for `rated` and
-- the kcal for `eaten`; `position` is the one-based rank for `shown`.
CREATE TABLE interaction (
    id INTEGER PRIMARY KEY,
    account INTEGER NOT NULL REFERENCES account (id) ON DELETE CASCADE,
    recipe INTEGER NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('shown', 'rated', 'unrated', 'eaten', 'uneaten')),
    value REAL,
    position INTEGER,
    at TEXT NOT NULL
);

-- Without it, deleting one account reads the whole log.
CREATE INDEX interaction_by_account ON interaction (account);

-- The log follows the tables it records, so no write to them can leave it out. Deleting an
-- account removes its ratings, meals and log together; by then the account is gone, so its
-- vanishing rows are not logged as something the person did.
CREATE TRIGGER rating_given AFTER INSERT ON rating
BEGIN
    INSERT INTO interaction (account, recipe, kind, value, at)
    VALUES (NEW.account, NEW.recipe, 'rated', NEW.stars, NEW.at);
END;

CREATE TRIGGER rating_changed AFTER UPDATE ON rating
BEGIN
    INSERT INTO interaction (account, recipe, kind, value, at)
    VALUES (NEW.account, NEW.recipe, 'rated', NEW.stars, NEW.at);
END;

CREATE TRIGGER rating_removed AFTER DELETE ON rating
WHEN EXISTS (SELECT 1 FROM account WHERE id = OLD.account)
BEGIN
    INSERT INTO interaction (account, recipe, kind, at)
    VALUES (OLD.account, OLD.recipe, 'unrated', strftime('%Y-%m-%dT%H:%M:%fZ', 'now'));
END;

CREATE TRIGGER meal_logged AFTER INSERT ON meal
BEGIN
    INSERT INTO interaction (account, recipe, kind, value, at)
    VALUES (NEW.account, NEW.recipe, 'eaten', NEW.kcal, NEW.at);
END;

CREATE TRIGGER meal_removed AFTER DELETE ON meal
WHEN EXISTS (SELECT 1 FROM account WHERE id = OLD.account)
BEGIN
    INSERT INTO interaction (account, recipe, kind, at)
    VALUES (OLD.account, OLD.recipe, 'uneaten', strftime('%Y-%m-%dT%H:%M:%fZ', 'now'));
END;
