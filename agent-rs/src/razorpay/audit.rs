use chrono::{DateTime, Utc};
use rusqlite::{Connection, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::sync::Mutex;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum AuditAction {
    Diagnosed { diagnosis: String, confidence: f64 },
    PolicyEvaluated { decision: String },
    RetryExecuted { idempotency_key: String },
    AlternateMethodOffered { method: String },
    Escalated { reason: String },
    Recovered { amount: u64 },
    Failed { error: String },
    Rollback { reason: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditRecord {
    pub record_id: String,
    pub payment_id: String,
    pub action: AuditAction,
    pub previous_hash: String,
    pub current_hash: String,
    pub timestamp: DateTime<Utc>,
    pub metadata: serde_json::Value,
}

pub struct FinancialAuditLedger {
    conn: Mutex<Connection>,
}

impl FinancialAuditLedger {
    pub fn new(db_path: &str) -> Result<Self> {
        let conn = Connection::open(db_path)?;
        conn.execute(
            "CREATE TABLE IF NOT EXISTS financial_audit (
                row_id INTEGER PRIMARY KEY AUTOINCREMENT,
                record_id TEXT NOT NULL UNIQUE,
                payment_id TEXT NOT NULL,
                action TEXT NOT NULL,
                previous_hash TEXT NOT NULL,
                current_hash TEXT NOT NULL,
                timestamp TEXT NOT NULL,
                metadata TEXT NOT NULL
            )",
            [],
        )?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    pub fn append(&self, record: &AuditRecord) -> Result<()> {
        let action_json = serde_json::to_string(&record.action)
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO financial_audit (record_id, payment_id, action, previous_hash, current_hash, timestamp, metadata)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            rusqlite::params![
                record.record_id,
                record.payment_id,
                action_json,
                record.previous_hash,
                record.current_hash,
                record.timestamp.to_rfc3339(),
                record.metadata.to_string(),
            ],
        )?;
        Ok(())
    }

    pub fn get_last_hash(&self) -> Result<String> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT current_hash FROM financial_audit ORDER BY row_id DESC LIMIT 1",
        )?;
        let mut rows = stmt.query([])?;
        if let Some(row) = rows.next()? {
            Ok(row.get(0)?)
        } else {
            Ok("genesis".to_string())
        }
    }

    pub fn validate_chain(&self) -> Result<bool> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT record_id, previous_hash, current_hash FROM financial_audit ORDER BY row_id ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?;

        let mut prev_hash = String::from("genesis");
        for row in rows {
            let (record_id, stored_prev_hash, stored_current_hash) = row?;
            if stored_prev_hash != prev_hash {
                return Ok(false);
            }
            let data = format!("{}{}", record_id, prev_hash);
            let computed_hash = hex::encode(Sha256::digest(data.as_bytes()));
            if stored_current_hash != computed_hash {
                return Ok(false);
            }
            prev_hash = stored_current_hash;
        }
        Ok(true)
    }

    pub fn get_records_for_payment(&self, payment_id: &str) -> Result<Vec<AuditRecord>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT record_id, payment_id, action, previous_hash, current_hash, timestamp, metadata
             FROM financial_audit WHERE payment_id = ?1 ORDER BY row_id ASC",
        )?;
        let rows = stmt.query_map([payment_id], |row| {
            let action_str: String = row.get(2)?;
            let ts_str: String = row.get(5)?;
            let meta_str: String = row.get(6)?;

            let action: AuditAction = serde_json::from_str(&action_str).unwrap_or_else(|e| {
                AuditAction::Failed {
                    error: format!("deserialization_failed: {}", e),
                }
            });
            let timestamp = DateTime::parse_from_rfc3339(&ts_str)
                .map(|dt| dt.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now());
            let metadata: serde_json::Value =
                serde_json::from_str(&meta_str).unwrap_or(serde_json::Value::Null);

            Ok(AuditRecord {
                record_id: row.get(0)?,
                payment_id: row.get(1)?,
                action,
                previous_hash: row.get(3)?,
                current_hash: row.get(4)?,
                timestamp,
                metadata,
            })
        })?;

        rows.collect()
    }

    pub fn get_recent_records(&self, limit: usize) -> Result<Vec<AuditRecord>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT record_id, payment_id, action, previous_hash, current_hash, timestamp, metadata
             FROM financial_audit ORDER BY row_id ASC LIMIT ?1",
        )?;
        let rows = stmt.query_map([limit as i64], |row| {
            let action_str: String = row.get(2)?;
            let ts_str: String = row.get(5)?;
            let meta_str: String = row.get(6)?;

            let action: AuditAction = serde_json::from_str(&action_str).unwrap_or_else(|e| {
                AuditAction::Failed {
                    error: format!("deserialization_failed: {}", e),
                }
            });
            let timestamp = DateTime::parse_from_rfc3339(&ts_str)
                .map(|dt| dt.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now());
            let metadata: serde_json::Value =
                serde_json::from_str(&meta_str).unwrap_or(serde_json::Value::Null);

            Ok(AuditRecord {
                record_id: row.get(0)?,
                payment_id: row.get(1)?,
                action,
                previous_hash: row.get(3)?,
                current_hash: row.get(4)?,
                timestamp,
                metadata,
            })
        })?;

        rows.collect()
    }
}
