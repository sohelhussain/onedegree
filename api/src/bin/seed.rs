use api::config::{extract_url_host, is_loopback_host};
use chrono::{Duration, NaiveDate};
use sqlx::postgres::PgPoolOptions;
use uuid::Uuid;

type SeedAction<'a> = (&'a str, i16, i32);
type SeedGoal<'a> = (&'a str, &'a str, &'a str, Vec<SeedAction<'a>>);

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

    let args: Vec<String> = std::env::args().skip(1).collect();
    let history_mode = args.iter().any(|a| a == "--history");
    let target_email = args
        .iter()
        .find(|a| !a.starts_with('-'))
        .cloned()
        .or_else(|| std::env::var("SEED_USER_EMAIL").ok());

    let pool = PgPoolOptions::new()
        .max_connections(2)
        .connect(&db_url)
        .await
        .expect("Failed to connect to local Postgres");

    sqlx::migrate!("./migrations")
        .run(&pool)
        .await
        .expect("Failed to run migrations");

    let user_row = match target_email {
        Some(ref email) => sqlx::query!(
            r#"
            SELECT id,
                   (now() AT TIME ZONE COALESCE(NULLIF(timezone, ''), 'UTC'))::date as "local_today!"
            FROM users
            WHERE lower(email) = lower($1)
            LIMIT 1
            "#,
            email
        )
        .fetch_optional(&pool)
        .await
        .expect("Failed to query user by email")
        .map(|r| (r.id, r.local_today)),
        None => sqlx::query!(
            r#"
            SELECT id,
                   (now() AT TIME ZONE COALESCE(NULLIF(timezone, ''), 'UTC'))::date as "local_today!"
            FROM users
            ORDER BY created_at DESC
            LIMIT 1
            "#
        )
        .fetch_optional(&pool)
        .await
        .expect("Failed to query local user")
        .map(|r| (r.id, r.local_today)),
    };

    let Some((user_id, local_today)) = user_row else {
        if let Some(ref email) = target_email {
            eprintln!("Refusing to seed: email '{email}' is not registered in the local database.");
        } else {
            eprintln!(
                "No local user found in users table. Sign in once locally, then run make seed."
            );
        }
        std::process::exit(1);
    };

    let samples: Vec<SeedGoal<'_>> = if history_mode {
        vec![
            (
                "Ship 1degree",
                "Daily product focus",
                "#10b981",
                vec![
                    ("45m deep coding", 45i16, 22i32),
                    ("Review open PRs", 20i16, 10i32),
                    ("Write daily test plan", 15i16, 7i32),
                    ("Triage bug reports", 15i16, 7i32),
                    ("Ship release notes", 10i16, 5i32),
                ],
            ),
            (
                "Flight Fitness",
                "Steady daily energy",
                "#3b82f6",
                vec![
                    ("30m run or walk", 30i16, 15i32),
                    ("10m mobility stretch", 10i16, 5i32),
                    ("20m core strength", 20i16, 10i32),
                    ("Hydration checkpoint", 10i16, 5i32),
                    ("Evening cooldown walk", 15i16, 7i32),
                ],
            ),
            (
                "Deep Reading",
                "Compound craft knowledge",
                "#f59e0b",
                vec![
                    ("25m technical book", 25i16, 12i32),
                    ("Capture 3 margin notes", 15i16, 7i32),
                    ("Review spaced flashcards", 10i16, 5i32),
                    ("Summarize key paper", 20i16, 10i32),
                    ("Teach one takeaway", 10i16, 5i32),
                ],
            ),
        ]
    } else {
        vec![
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
        ]
    };

    let mut seeded_goals = 0usize;
    let mut goal_action_ids: Vec<(usize, usize, Uuid, i32)> = Vec::new();

    for (goal_idx, (title, desc, color, actions)) in samples.into_iter().enumerate() {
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

        if history_mode {
            sqlx::query!(
                r#"
                UPDATE goals
                SET created_at = LEAST(created_at, now() - interval '400 days'),
                    start_date = LEAST(start_date, (now() - interval '400 days')::date)
                WHERE id = $1
                "#,
                goal_id
            )
            .execute(&pool)
            .await
            .expect("Failed to backdate seeded goal");
        }

        for (action_idx, (act_title, minutes, coins)) in actions.into_iter().enumerate() {
            let act_exists: Option<Uuid> = sqlx::query_scalar!(
                "SELECT id FROM daily_actions WHERE goal_id = $1 AND title = $2 AND is_archived = FALSE LIMIT 1",
                goal_id,
                act_title
            )
            .fetch_optional(&pool)
            .await
            .expect("Failed to check existing action");

            let action_id = match act_exists {
                Some(id) => id,
                None => sqlx::query_scalar!(
                    r#"
                    INSERT INTO daily_actions (goal_id, user_id, title, duration_minutes, coin_reward)
                    VALUES ($1, $2, $3, $4, $5)
                    RETURNING id
                    "#,
                    goal_id,
                    user_id,
                    act_title,
                    minutes,
                    coins
                )
                .fetch_one(&pool)
                .await
                .expect("Failed to insert sample action"),
            };

            if history_mode {
                sqlx::query!(
                    r#"
                    UPDATE daily_actions
                    SET created_at = LEAST(created_at, now() - interval '400 days')
                    WHERE id = $1
                    "#,
                    action_id
                )
                .execute(&pool)
                .await
                .expect("Failed to backdate seeded action");
            }

            goal_action_ids.push((goal_idx, action_idx, action_id, coins));
        }
    }

    if !history_mode {
        println!("Seeded {seeded_goals} new sample goals for local user {user_id}.");
        return;
    }

    sqlx::query!(
        "UPDATE users SET created_at = LEAST(created_at, now() - interval '400 days') WHERE id = $1",
        user_id
    )
    .execute(&pool)
    .await
    .expect("Failed to backdate user created_at");

    let mut action_ids: Vec<Uuid> = Vec::new();
    let mut log_dates: Vec<NaiveDate> = Vec::new();
    let mut statuses: Vec<String> = Vec::new();
    let mut coins_earned: Vec<i32> = Vec::new();

    // Generate 400 days (days_ago 1..=399 + today for a solid current streak)
    for days_ago in 0..400_i64 {
        let log_date = local_today - Duration::days(days_ago);
        // Deterministic wave so chart climbs smoothly with varied heatmap levels (0..4)
        // and keeps recent 12 days >= 50% for an active streak while leaving one action noticeably weakest on radar.
        for &(goal_idx, action_idx, action_id, coins) in &goal_action_ids {
            let phase = (days_ago as usize + goal_idx * 3 + action_idx * 5) % 10;
            let done = if days_ago <= 10 {
                // Strong recent streak; action_idx == 4 intentionally lags to show clear weakest action
                if action_idx == 4 {
                    phase < 3
                } else {
                    phase < 8
                }
            } else if days_ago > 300 {
                // Early history: lighter consistency (levels 1-2)
                if action_idx == 4 {
                    phase < 2
                } else {
                    phase < 4
                }
            } else {
                // Mid history: alternating productive & quiet stretches across heat map levels
                let cycle = (days_ago as usize / 7 + goal_idx) % 4;
                if cycle == 0 && days_ago % 9 == 0 {
                    false
                } else if action_idx == 4 {
                    phase < 3
                } else {
                    phase < (6 + cycle.min(2))
                }
            };

            if done {
                action_ids.push(action_id);
                log_dates.push(log_date);
                statuses.push("done".to_string());
                coins_earned.push(coins);
            } else if days_ago > 0 && phase == 9 {
                action_ids.push(action_id);
                log_dates.push(log_date);
                statuses.push("missed".to_string());
                coins_earned.push(0);
            }
        }
    }

    let inserted = sqlx::query!(
        r#"
        INSERT INTO action_logs (user_id, action_id, log_date, status, coins_earned)
        SELECT $1, u.action_id, u.log_date, u.status, u.coins_earned
        FROM UNNEST($2::uuid[], $3::date[], $4::text[], $5::int4[])
             AS u(action_id, log_date, status, coins_earned)
        ON CONFLICT (action_id, log_date) DO NOTHING
        "#,
        user_id,
        &action_ids,
        &log_dates,
        &statuses,
        &coins_earned
    )
    .execute(&pool)
    .await
    .expect("Failed to batch insert history action_logs")
    .rows_affected();

    println!(
        "Seeded {seeded_goals} new goals and {inserted} history ticks over 400 days for local user {user_id}."
    );
}
