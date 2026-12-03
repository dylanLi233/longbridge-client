use std::path::Path;

use rusqlite::{Connection, OptionalExtension, params};

use crate::{Candle, Result, SourceKind, market::HistoryRequest, socket::wire_period};

pub(crate) struct CandleCache(Connection);

impl CandleCache {
    pub fn open(path: &Path) -> Result<Self> {
        let connection = Connection::open(path)?;
        connection.execute_batch(
            "CREATE TABLE IF NOT EXISTS lb_candles (
                source TEXT NOT NULL,
                symbol TEXT NOT NULL,
                period INTEGER NOT NULL,
                data TEXT NOT NULL,
                PRIMARY KEY (source, symbol, period)
            ) WITHOUT ROWID;",
        )?;
        Ok(Self(connection))
    }

    pub fn load(&self, source: SourceKind, job: &HistoryRequest) -> Result<Option<Vec<Candle>>> {
        let row = self
            .0
            .query_row(
                "SELECT data FROM lb_candles WHERE source = ?1 AND symbol = ?2 AND period = ?3",
                params![
                    source_key(source),
                    &job.symbol,
                    wire_period(job.period) as i32
                ],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        row.map(|data| serde_json::from_str(&data).map_err(Into::into))
            .transpose()
    }

    pub fn save(&self, source: SourceKind, job: &HistoryRequest, candles: &[Candle]) -> Result<()> {
        self.0.execute(
            "INSERT INTO lb_candles (source, symbol, period, data) VALUES (?1, ?2, ?3, ?4)
                ON CONFLICT(source, symbol, period) DO UPDATE SET data = excluded.data",
            params![
                source_key(source),
                &job.symbol,
                wire_period(job.period) as i32,
                serde_json::to_string(candles)?,
            ],
        )?;
        Ok(())
    }
}

fn source_key(source: SourceKind) -> &'static str {
    match source {
        SourceKind::Private => "private",
        SourceKind::OpenApi => "openapi",
    }
}
