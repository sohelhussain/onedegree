use api::config::{extract_url_host, is_loopback_host};
use sqlx::postgres::PgPoolOptions;
use uuid::Uuid;

#[tokio::main]
async fn main() {
    dotenvy::dotenv().ok();

    let db_url = std::env::var("DATABASE_URL")
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:5432/onedegree".to_string());
    let db_host = extract_url_host(&db_url).unwrap_or_default();
    if !is_loopback_host(&db_host) {
        eprintln!(
            "Refusing to run seed: DATABASE_URL host '{}' is not localhost/loopback.",
            db_host
        );
        std::process::exit(1);
    }

    let pool = PgPoolOptions::new()
        .max_connections(2)
        .connect(&db_url)
        .await
        .expect("Failed to connect to local Postgres");

    sqlx::migrate!("./migrations")
        .run(&pool)
        .await
        .expect("Failed to run migrations");

    let target_email = std::env::args()
        .nth(1)
        .or_else(|| std::env::var("SEED_USER_EMAIL").ok());

    let user_id: Option<Uuid> = match target_email {
        Some(ref email) => {
            sqlx::query_scalar!("SELECT id FROM users WHERE email = $1 LIMIT 1", email)
                .fetch_optional(&pool)
                .await
                .expect("Failed to query user by email")
        }
        None => sqlx::query_scalar!("SELECT id FROM users ORDER BY created_at DESC LIMIT 1")
            .fetch_optional(&pool)
            .await
            .expect("Failed to query local user"),
    };

    let Some(user_id) = user_id else {
        eprintln!("No local user found in users table. Sign in once locally, then run make seed.");
        std::process::exit(1);
    };

    let samples = [
        (
            "Ship 1degree",
            "Daily product focus",
            "#10b981",
            vec![
                ("45m deep coding", 45i16, 22i32),
                ("Review open PRs", 20i16, 10i32),
            ],
        ),
        (
            "Flight Fitness",
            "Steady daily energy",
            "#3b82f6",
            vec![
                ("30m run or walk", 30i16, 15i32),
                ("10m mobility stretch", 10i16, 5i32),
            ],
        ),
    ];

    let mut seeded_goals = 0usize;
    for (title, desc, color, actions) in samples {
        let existing: Option<Uuid> = sqlx::query_scalar!(
            "SELECT id FROM goals WHERE user_id = $1 AND title = $2 AND is_archived = FALSE LIMIT 1",
            user_id,
            title
        )
        .fetch_optional(&pool)
        .await
        .expect("Failed to check existing goal");

        let goal_id = match existing {
            Some(id) => id,
            None => {
                seeded_goals += 1;
                sqlx::query_scalar!(
                    r#"
                    INSERT INTO goals (user_id, title, description, color_hex)
                    VALUES ($1, $2, $3, $4)
                    RETURNING id
                    "#,
                    user_id,
                    title,
                    desc,
                    color
                )
                .fetch_one(&pool)
                .await
                .expect("Failed to insert sample goal")
            }
        };

        for (act_title, minutes, coins) in actions {
            let act_exists: Option<Uuid> = sqlx::query_scalar!(
                "SELECT id FROM daily_actions WHERE goal_id = $1 AND title = $2 AND is_archived = FALSE LIMIT 1",
                goal_id,
                act_title
            )
            .fetch_optional(&pool)
            .await
            .expect("Failed to check existing action");

            if act_exists.is_none() {
                sqlx::query!(
                    r#"
                    INSERT INTO daily_actions (goal_id, user_id, title, duration_minutes, coin_reward)
                    VALUES ($1, $2, $3, $4, $5)
                    "#,
                    goal_id,
                    user_id,
                    act_title,
                    minutes,
                    coins
                )
                .execute(&pool)
                .await
                .expect("Failed to insert sample action");
            }
        }
    }

    println!("Seeded {seeded_goals} new sample goals for local user {user_id}.");
}
