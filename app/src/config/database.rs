use laravel::config::database::{ConnectionConfig, Database};
use laravel::config::{self, Env};

#[config::section]
fn database(env: &Env) -> Database {
    let mut database = Database::from_env(env);

    database
        .add_connection(
            "postgres",
            ConnectionConfig::new("postgres://postgres@127.0.0.1/laravel"),
        )
        .apply_env(env);

    if testing_without_a_database(env) {
        database.add_connection("sqlite", ConnectionConfig::new("sqlite::memory:"));
        database.default = "sqlite".into();
    }

    database
}

/// The tests of a clean checkout, with no `.env`, run on SQLite in memory. CI names its Postgres.
fn testing_without_a_database(env: &Env) -> bool {
    env.get::<String>("APP_ENV").as_deref() == Some("testing")
        && env.get::<String>("DB_CONNECTION").is_none()
        && env.get::<String>("DATABASE_URL").is_none()
}
