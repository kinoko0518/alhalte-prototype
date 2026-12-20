//! Login authentication, session lifecycle, and `session` SQLite persistence for `maitre-d`.

use carte::{SessionId, UserId};
use jiff::Timestamp;
use rusqlite::{OptionalExtension, params};

use crate::MaitreD;
use crate::account::{find_account_by_username_on, verify_password};
use crate::error::MaitreDError;
use crate::types::{AuthRequest, AuthResponse};

/// Session cookie name used by Alhalte Restaurant servers.
pub const SESSION_COOKIE_NAME: &str = "alhalte_session";

/// Active session row resolved from `session`.
#[derive(Clone, Copy, Debug)]
pub struct ActiveSession {
    /// Active 128-bit session identifier.
    pub session_id: SessionId,
    /// Authenticated account identifier.
    pub user_id: UserId,
    /// Session expiration UNIX timestamp (seconds).
    pub expired_at: i64,
}

impl MaitreD {
    /// Authenticates credentials and creates a new session.
    pub fn authenticate(&self, req: AuthRequest) -> Result<AuthResponse, MaitreDError> {
        let account = {
            let conn = self.lock_db()?;
            find_account_by_username_on(&conn, &req.username)?
        }
        .ok_or(MaitreDError::Unauthorized)?;

        if !verify_password(&req.password, &account.pwdhash, &self.inner.pepper)? {
            return Err(MaitreDError::Unauthorized);
        }

        let session_id = SessionId::random()?;
        let expired_at = Timestamp::now()
            .as_second()
            .saturating_add(self.config().maitre_d.session_ttl_secs);
        {
            let conn = self.lock_db()?;
            conn.execute(
                "INSERT INTO session (session_id, user_id, expired_at) VALUES (?1, ?2, ?3)",
                params![
                    session_id.as_bytes().as_slice(),
                    account.user_id.as_bytes().as_slice(),
                    expired_at,
                ],
            )?;
        }

        Ok(AuthResponse {
            session_id,
            user_id: account.user_id,
            username: account.username,
            dispname: account.dispname,
            icon: account.icon,
            expired_at,
        })
    }

    /// Resolves an active non-expired session by `session_id`.
    ///
    /// Expired sessions found during lookup are deleted from the `session` table.
    pub fn resolve_session(
        &self,
        session_id: SessionId,
    ) -> Result<Option<ActiveSession>, MaitreDError> {
        let conn = self.lock_db()?;
        let row: Option<(Vec<u8>, i64)> = conn
            .query_row(
                "SELECT user_id, expired_at FROM session WHERE session_id = ?1",
                [session_id.as_bytes().as_slice()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;

        let Some((user_bytes, expired_at)) = row else {
            return Ok(None);
        };

        let now = Timestamp::now().as_second();
        if expired_at <= now {
            conn.execute(
                "DELETE FROM session WHERE session_id = ?1",
                [session_id.as_bytes().as_slice()],
            )?;
            return Ok(None);
        }

        let user_id = UserId::from_slice(&user_bytes)?;
        Ok(Some(ActiveSession {
            session_id,
            user_id,
            expired_at,
        }))
    }

    /// Deletes a session on logout.
    pub fn logout(&self, session_id: SessionId) -> Result<(), MaitreDError> {
        let conn = self.lock_db()?;
        conn.execute(
            "DELETE FROM session WHERE session_id = ?1",
            [session_id.as_bytes().as_slice()],
        )?;
        Ok(())
    }
}
