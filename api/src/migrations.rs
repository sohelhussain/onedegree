use sqlx::PgPool;
use sqlx::migrate::Migrator;
use std::collections::HashSet;

use crate::config::AppEnv;

/// Returns the embedded migrator compiled from `./migrations`.
pub fn embedded_migrator(ignore_missing: bool) -> Migrator {
    let mut migrator = sqlx::migrate!("./migrations");
    if ignore_missing {
        migrator.set_ignore_missing(true);
    }
    migrator
}

/// Returns sorted embedded migration versions not present in `applied_versions`.
pub fn find_pending_versions(migrator: &Migrator, applied_versions: &HashSet<i64>) -> Vec<i64> {
    let mut pending: Vec<i64> = migrator
        .iter()
        .filter(|m| !m.migration_type.is_down_migration())
        .map(|m| m.version)
        .filter(|v| !applied_versions.contains(v))
        .collect();
    pending.sort_unstable();
    pending
}

/// Applies all embedded migrations against `pool`.
pub async fn run_migrations(pool: &PgPool, app_env: AppEnv) -> Result<(), String> {
    let migrator = embedded_migrator(!app_env.is_production_like());
    migrator
        .run(pool)
        .await
        .map_err(|err| format!("Database migration failed: {}", err))
}

/// Verifies all embedded migrations are already applied in `pool`; refuses startup if any are pending.
pub async fn ensure_no_pending_migrations(pool: &PgPool, app_env: AppEnv) -> Result<(), String> {
    let applied_rows: Result<Vec<i64>, sqlx::Error> =
        sqlx::query_scalar("SELECT version FROM _sqlx_migrations WHERE success = true")
            .fetch_all(pool)
            .await;

    let applied_versions: HashSet<i64> = match applied_rows {
        Ok(rows) => rows.into_iter().collect(),
        Err(sqlx::Error::Database(db_err)) if db_err.code().as_deref() == Some("42P01") => {
            return Err(format!(
                "Refusing to start in {:?}: database has not been initialized (_sqlx_migrations missing). Run `api migrate` first.",
                app_env
            ));
        }
        Err(err) => {
            return Err(format!(
                "Refusing to start in {:?}: failed to inspect applied migrations ({})",
                app_env, err
            ));
        }
    };

    let migrator = embedded_migrator(false);
    let pending = find_pending_versions(&migrator, &applied_versions);
    if !pending.is_empty() {
        return Err(format!(
            "Refusing to start in {:?}: {} pending database migration(s) ({:?}). Run `api migrate` before starting the server.",
            app_env,
            pending.len(),
            pending
        ));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_find_pending_versions_detects_missing_and_clears_when_all_applied() {
        let migrator = embedded_migrator(false);
        let mut all_applied = HashSet::new();
        for m in migrator.iter() {
            if !m.migration_type.is_down_migration() {
                all_applied.insert(m.version);
            }
        }
        assert!(!all_applied.is_empty());
        assert!(find_pending_versions(&migrator, &all_applied).is_empty());

        let first = *all_applied.iter().min().unwrap();
        all_applied.remove(&first);
        assert_eq!(find_pending_versions(&migrator, &all_applied), vec![first]);
    }
}
