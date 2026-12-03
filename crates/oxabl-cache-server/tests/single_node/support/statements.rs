//! Statements run straight on the metadata database, as an operator with direct access would.

use super::backend::Backend;
use super::rows::postgres_url;
use super::server::Server;
use rusqlite::Connection;

/// Runs `sql`, statements without results, on the metadata database, as an operator with
/// direct access would.
pub fn execute(server: &Server, sql: &str) {
    match crate::BACKEND {
        Backend::Sqlite => {
            let db = Connection::open(server.dir.join("meta.db")).expect("open metadata");
            db.busy_timeout(std::time::Duration::from_secs(10))
                .expect("busy timeout");
            db.execute_batch(sql).expect("execute");
        }
        Backend::Postgres => {
            let url = postgres_url(server);
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("runtime")
                .block_on(async {
                    let (client, connection) = tokio_postgres::connect(&url, tokio_postgres::NoTls)
                        .await
                        .expect("connect");
                    tokio::spawn(connection);
                    client.batch_execute(sql).await.expect("execute");
                })
        }
    }
}
