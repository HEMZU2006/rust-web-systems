mod handlers;
use handlers::{decrement, get_counter, increment, login, logout, me, register, reset};
use sqlx::PgPool;
use tracing::info;

use axum::{
    Router,
    routing::{get, post},
};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    //setting cvariables and logs
    dotenvy::dotenv().ok();
    tracing_subscriber::fmt().init();

    //configrung server and connecting to the database
    let database_url = std::env::var("DATABASE_URL")?;
    let pool = PgPool::connect(&database_url).await?;
    sqlx::migrate!("./migrations").run(&pool).await?;
    info!("Connected to PostgreSQL!");

    //Setting the endpoints
    let app = Router::new()
        .route("/register", post(register))
        .route("/login", post(login))
        .route("/logout", post(logout))
        .route("/me", get(me))
        .route("/counter", get(get_counter))
        .route("/counter/increment", post(increment))
        .route("/counter/decrement", post(decrement))
        .route("/counter/reset", post(reset))
        .with_state(pool);

    // Connecting the server to port and listening for incoming connections
    let port = std::env::var("PORT").unwrap_or_else(|_| "3000".to_string());
    let listener = tokio::net::TcpListener::bind(format!("0.0.0.0:{port}")).await?;
    info!("Listening on 0.0.0.0:{port}");

    axum::serve(listener, app).await?;
    Ok(())
}
