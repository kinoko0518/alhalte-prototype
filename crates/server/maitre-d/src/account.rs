//! Account registration, password hashing (Argon2id + pepper), profile/icon management,
//! and `accounts` SQLite persistence for `maitre-d`.

use std::collections::{BTreeMap, HashSet};

use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::{Algorithm, Argon2, Params, Version};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use carte::{CarteError, TinId, UserId};
use rusqlite::{Connection, ErrorCode, OptionalExtension, params};

use crate::error::MaitreDError;
use crate::session::ActiveSession;
use crate::types::{
    CurrentResponse, RegisterRequest, RegisterResponse, UpdateAccountRequest, UserProfile,
};
use crate::{MaitreD, require_public_policy};

/// Maximum number of user IDs accepted by batch profile resolution.
pub const MAX_USERS_BATCH: usize = 128;

const ICON_META: &str = "filename = \"icon.webp\"\nmimetype = \"image/webp\"\n";

/// Stored account row from `accounts`.
#[derive(Clone, Debug)]
pub(crate) struct AccountRecord {
    pub(crate) user_id: UserId,
    pub(crate) username: String,
    pub(crate) pwdhash: Vec<u8>,
    pub(crate) dispname: String,
    pub(crate) icon: Option<TinId>,
}

/// Reads the `ALHALTE_PEPPER` environment variable and rejects missing or empty values.
pub fn pepper_from_env() -> Result<Vec<u8>, MaitreDError> {
    let raw = std::env::var_os("ALHALTE_PEPPER").ok_or(MaitreDError::MissingPepper)?;
    let bytes = raw.into_encoded_bytes();
    if bytes.is_empty() {
        return Err(MaitreDError::MissingPepper);
    }
    Ok(bytes)
}

/// Validates that `username` strictly matches `[a-z0-9_]{3,32}`.
#[must_use]
pub fn validate_username(username: &str) -> bool {
    let bytes = username.as_bytes();
    if bytes.len() < 3 || bytes.len() > 32 {
        return false;
    }
    bytes
        .iter()
        .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_'))
}

fn argon2_instance(pepper: &[u8]) -> Result<Argon2<'_>, MaitreDError> {
    Argon2::new_with_secret(
        pepper,
        Algorithm::Argon2id,
        Version::V0x13,
        Params::default(),
    )
    .map_err(|e| MaitreDError::PasswordHash(e.to_string()))
}

fn hash_password(password: &str, pepper: &[u8]) -> Result<Vec<u8>, MaitreDError> {
    let mut salt_bytes = [0u8; 16];
    getrandom::fill(&mut salt_bytes).map_err(|e| CarteError::Rng(e.to_string()))?;
    let salt = SaltString::encode_b64(&salt_bytes)
        .map_err(|e| MaitreDError::PasswordHash(e.to_string()))?;

    let phc = argon2_instance(pepper)?
        .hash_password(password.as_bytes(), &salt)
        .map_err(|e| MaitreDError::PasswordHash(e.to_string()))?;
    Ok(phc.to_string().into_bytes())
}

/// Verifies `password` against a stored PHC-formatted Argon2id hash using `pepper`.
pub(crate) fn verify_password(
    password: &str,
    pwdhash: &[u8],
    pepper: &[u8],
) -> Result<bool, MaitreDError> {
    let phc_str = std::str::from_utf8(pwdhash)
        .map_err(|e| MaitreDError::PasswordHash(format!("invalid UTF-8 pwdhash: {e}")))?;
    let parsed =
        PasswordHash::new(phc_str).map_err(|e| MaitreDError::PasswordHash(e.to_string()))?;

    match argon2_instance(pepper)?.verify_password(password.as_bytes(), &parsed) {
        Ok(()) => Ok(true),
        Err(argon2::password_hash::Error::Password) => Ok(false),
        Err(e) => Err(MaitreDError::PasswordHash(e.to_string())),
    }
}

fn decode_icon_base64(raw: &str) -> Result<Vec<u8>, MaitreDError> {
    let trimmed = raw.trim();
    let b64_part = if let Some(after_scheme) = trimmed.strip_prefix("data:") {
        let Some((_, data)) = after_scheme.split_once(";base64,") else {
            return Err(MaitreDError::BadRequest(
                "invalid data URI for icon: expected ';base64,'".into(),
            ));
        };
        data
    } else {
        trimmed
    };
    let b64_trimmed = b64_part.trim();
    if b64_trimmed.is_empty() {
        return Err(MaitreDError::BadRequest(
            "icon base64 data must not be empty".into(),
        ));
    }
    STANDARD
        .decode(b64_trimmed)
        .map_err(|e| MaitreDError::BadRequest(format!("invalid base64 icon: {e}")))
}

fn parse_opt_tin(bytes: Option<Vec<u8>>) -> Result<Option<TinId>, MaitreDError> {
    Ok(bytes.map(|b| TinId::from_slice(&b)).transpose()?)
}

fn query_profile_row(
    conn: &Connection,
    user_id: UserId,
) -> Result<Option<UserProfile>, MaitreDError> {
    let mut stmt =
        conn.prepare_cached("SELECT username, dispname, icon FROM accounts WHERE user_id = ?1")?;
    let row = stmt
        .query_row([user_id.as_bytes().as_slice()], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<Vec<u8>>>(2)?,
            ))
        })
        .optional()?;
    row.map(|(username, dispname, icon_bytes)| {
        Ok(UserProfile {
            user_id,
            username,
            dispname,
            icon: parse_opt_tin(icon_bytes)?,
        })
    })
    .transpose()
}

pub(crate) fn find_account_by_username_on(
    conn: &Connection,
    username: &str,
) -> Result<Option<AccountRecord>, MaitreDError> {
    let row = conn
        .query_row(
            "SELECT user_id, username, pwdhash, dispname, icon
             FROM accounts
             WHERE username = ?1",
            [username],
            |r| {
                Ok((
                    r.get::<_, Vec<u8>>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Vec<u8>>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, Option<Vec<u8>>>(4)?,
                ))
            },
        )
        .optional()?;

    row.map(|(user_bytes, username, pwdhash, dispname, icon_bytes)| {
        Ok(AccountRecord {
            user_id: UserId::from_slice(&user_bytes)?,
            username,
            pwdhash,
            dispname,
            icon: parse_opt_tin(icon_bytes)?,
        })
    })
    .transpose()
}

impl MaitreD {
    /// Registers a new user account, enforcing `account-policy`, username format, and icon upload.
    pub fn register_account(&self, req: RegisterRequest) -> Result<RegisterResponse, MaitreDError> {
        require_public_policy(
            self.config().maitre_d.account_policy,
            "account registration is disabled (account-policy = private)",
        )?;
        if !validate_username(&req.username) {
            return Err(MaitreDError::BadRequest(
                "username must match [a-z0-9_]{3,32}".into(),
            ));
        }
        if req.password.is_empty() {
            return Err(MaitreDError::BadRequest(
                "password must not be empty".into(),
            ));
        }
        if req.dispname.trim().is_empty() {
            return Err(MaitreDError::BadRequest(
                "dispname must not be empty".into(),
            ));
        }
        {
            let conn = self.lock_db()?;
            let exists: Option<i64> = conn
                .query_row(
                    "SELECT 1 FROM accounts WHERE username = ?1 LIMIT 1",
                    [req.username.as_str()],
                    |r| r.get(0),
                )
                .optional()?;
            if exists.is_some() {
                return Err(MaitreDError::Conflict(format!(
                    "username '{}' already exists",
                    req.username
                )));
            }
        }

        let icon_bytes = req.icon.as_deref().map(decode_icon_base64).transpose()?;
        let user_id = UserId::random()?;
        let pwdhash = hash_password(&req.password, &self.inner.pepper)?;
        let icon_tin = icon_bytes
            .as_deref()
            .map(|bytes| self.store_account_icon(user_id, bytes))
            .transpose()?;

        let insert_res = {
            let conn = self.lock_db()?;
            let icon_blob: Option<&[u8]> = icon_tin.as_ref().map(|t| t.as_bytes().as_slice());
            match conn.execute(
                "INSERT INTO accounts (user_id, username, pwdhash, dispname, icon)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    user_id.as_bytes().as_slice(),
                    req.username.as_str(),
                    pwdhash.as_slice(),
                    req.dispname.as_str(),
                    icon_blob,
                ],
            ) {
                Ok(_) => Ok(()),
                Err(rusqlite::Error::SqliteFailure(err, _))
                    if err.code == ErrorCode::ConstraintViolation =>
                {
                    Err(MaitreDError::Conflict(format!(
                        "username '{}' already exists",
                        req.username
                    )))
                }
                Err(e) => Err(MaitreDError::Db(e)),
            }
        };

        if let Err(err) = insert_res {
            if let Some(tin) = icon_tin {
                let _ = self.cellar().abandon(user_id, tin);
            }
            return Err(err);
        }

        Ok(RegisterResponse {
            user_id,
            username: req.username,
            dispname: req.dispname,
            icon: icon_tin,
        })
    }

    /// Fetches the current authenticated account profile for `session`.
    pub fn current_account(
        &self,
        session: &ActiveSession,
    ) -> Result<CurrentResponse, MaitreDError> {
        let profile = {
            let conn = self.lock_db()?;
            query_profile_row(&conn, session.user_id)?
        }
        .ok_or(MaitreDError::Unauthorized)?;
        Ok(CurrentResponse {
            user_id: profile.user_id,
            username: profile.username,
            dispname: profile.dispname,
            icon: profile.icon,
            expired_at: session.expired_at,
        })
    }

    /// Updates `dispname` and/or `icon` for the authenticated user.
    pub fn update_account(
        &self,
        session: &ActiveSession,
        req: UpdateAccountRequest,
    ) -> Result<CurrentResponse, MaitreDError> {
        if let Some(ref dispname) = req.dispname
            && dispname.trim().is_empty()
        {
            return Err(MaitreDError::BadRequest(
                "dispname must not be empty".into(),
            ));
        }

        let icon_update = match req.icon.as_deref() {
            None => None,
            Some(raw) if raw.trim().is_empty() => Some(None),
            Some(raw) => {
                let bytes = decode_icon_base64(raw)?;
                Some(Some(self.store_account_icon(session.user_id, &bytes)?))
            }
        };

        let profile = {
            let mut conn = self.lock_db()?;
            let tx = conn.transaction()?;
            let current =
                query_profile_row(&tx, session.user_id)?.ok_or(MaitreDError::Unauthorized)?;

            let next_dispname = req
                .dispname
                .as_deref()
                .map_or(current.dispname, str::to_owned);
            let next_icon = icon_update.unwrap_or(current.icon);

            if req.dispname.is_some() || icon_update.is_some() {
                let icon_blob: Option<&[u8]> = next_icon.as_ref().map(|t| t.as_bytes().as_slice());
                tx.execute(
                    "UPDATE accounts SET dispname = ?1, icon = ?2 WHERE user_id = ?3",
                    params![
                        next_dispname,
                        icon_blob,
                        session.user_id.as_bytes().as_slice()
                    ],
                )?;
            }
            tx.commit()?;

            UserProfile {
                user_id: session.user_id,
                username: current.username,
                dispname: next_dispname,
                icon: next_icon,
            }
        };

        Ok(CurrentResponse {
            user_id: profile.user_id,
            username: profile.username,
            dispname: profile.dispname,
            icon: profile.icon,
            expired_at: session.expired_at,
        })
    }

    /// Looks up a public user profile by `username`.
    pub fn get_user_by_username(&self, username: &str) -> Result<UserProfile, MaitreDError> {
        if !validate_username(username) {
            return Err(MaitreDError::BadRequest(
                "username must match [a-z0-9_]{3,32}".into(),
            ));
        }
        let account = {
            let conn = self.lock_db()?;
            find_account_by_username_on(&conn, username)?
        }
        .ok_or_else(|| MaitreDError::NotFound(format!("user '{username}' not found")))?;
        Ok(UserProfile {
            user_id: account.user_id,
            username: account.username,
            dispname: account.dispname,
            icon: account.icon,
        })
    }

    /// Resolves public user profiles for a batch of up to [`MAX_USERS_BATCH`] `user_ids`.
    pub fn resolve_profiles_batch(
        &self,
        user_ids: &[UserId],
    ) -> Result<Vec<UserProfile>, MaitreDError> {
        if user_ids.len() > MAX_USERS_BATCH {
            return Err(MaitreDError::BadRequest(format!(
                "user_ids count {} exceeds maximum {MAX_USERS_BATCH}",
                user_ids.len()
            )));
        }
        let conn = self.lock_db()?;
        let mut seen = HashSet::with_capacity(user_ids.len());
        let mut out = Vec::with_capacity(user_ids.len());

        for &uid in user_ids {
            if seen.insert(uid)
                && let Some(profile) = query_profile_row(&conn, uid)?
            {
                out.push(profile);
            }
        }
        Ok(out)
    }

    /// Resolves `UserId -> dispname` mappings for room backup generation.
    pub fn resolve_dispnames(
        &self,
        user_ids: &[UserId],
    ) -> Result<BTreeMap<UserId, String>, MaitreDError> {
        let conn = self.lock_db()?;
        let mut stmt = conn.prepare_cached("SELECT dispname FROM accounts WHERE user_id = ?1")?;
        let mut names = BTreeMap::new();
        for &uid in user_ids {
            if let Some(dispname) = stmt
                .query_row([uid.as_bytes().as_slice()], |r| r.get::<_, String>(0))
                .optional()?
            {
                names.insert(uid, dispname);
            }
        }
        Ok(names)
    }

    fn store_account_icon(&self, user_id: UserId, bytes: &[u8]) -> Result<TinId, MaitreDError> {
        let limit = self.cellar().config().bindable_bytes_limit();
        let stored = self
            .cellar()
            .store_with_meta(user_id, bytes, ICON_META)
            .map_err(|e| MaitreDError::from_cellar_store(e, bytes.len(), limit))?;
        Ok(stored.tin_id)
    }
}
