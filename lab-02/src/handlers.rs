use axum::{Json, extract::State, http::{HeaderMap, StatusCode}};
use serde::Deserialize;
use serde_json::{Value, json};
use tracing::{error,info};
use sqlx::PgPool;
use uuid::Uuid;
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier};



#[derive(Deserialize)]
pub struct AuthInput {
    username: String,
    password: String,
}

//Helper functions
pub fn hash_password(password: &str) -> Option<String> {
    Argon2::default()
        .hash_password(password.as_bytes())
        .ok()
        .map(|h| h.to_string())
}

pub fn verify_password(password: &str, stored_hash: &str) -> bool {
    let Ok(parsed) = PasswordHash::new(stored_hash) else {
        return false;
    };
    Argon2::default()
        .verify_password(password.as_bytes(), &parsed)
        .is_ok()
}

pub fn is_valid_credentials(username: &str, password: &str) -> bool {
    let user = username.trim();
    user.chars().count() > 2 && password.chars().count() > 7 && user != password && !user.is_empty() && !password.is_empty()
}

//Endpoint handlers
pub async fn register(State(pool):State<PgPool>,Json(input): Json<AuthInput>) -> StatusCode {

    // setting up variables
    let username = input.username.trim();
    let password = input.password.trim();

    // validating the username and password as per standard  rules 
    if !is_valid_credentials(username,password) {
        return StatusCode::BAD_REQUEST;
    }

    //Hashing password
    let Some(password_hash) = hash_password(password) else {
    return StatusCode::INTERNAL_SERVER_ERROR;
    };

    // inserting the username and password in the DB
     let result = sqlx::query("INSERT INTO users (username, password_hash) VALUES ($1, $2)")
        .bind(username)
        .bind(password_hash)
        .execute(&pool)
        .await;
    
    // Status codes according to response from the .await 
     match result {
        // Suscessfull
        Ok(_) => {
            info!("User registered: {username}");
            StatusCode::CREATED
        }
        // User already exist
        Err(e) if e.as_database_error().is_some_and(|db| db.is_unique_violation()) => {
            StatusCode::CONFLICT
        }
        //other errors
        Err(e) => {
            error!("Failed to insert user: {e}");
            StatusCode::INTERNAL_SERVER_ERROR
        }
    }
}

pub async fn login(State(pool): State<PgPool>,Json(input): Json<AuthInput>) -> Result<String, StatusCode> {
    
    // finding the user in the DB using username
    let (user_id, stored_hash): (Uuid, String) = sqlx::query_as("SELECT id, password_hash FROM users WHERE username = $1")
    .bind(input.username.trim())
    .fetch_optional(&pool)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    .ok_or(StatusCode::UNAUTHORIZED)?;  

    // vwerifying the hashed password against login input password 
      if !verify_password(input.password.trim(), &stored_hash) {
        return Err(StatusCode::UNAUTHORIZED);
    }

    // generating a new unique session token
    let token = Uuid::new_v4().to_string();
    sqlx::query("INSERT INTO session (token, user_id, expires_at) VALUES ($1, $2, NOW() + INTERVAL '1 day')")
    .bind(&token)
    .bind(user_id)
    .execute(&pool)  
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    

    // terminal logs and returning token (200 OK)
    info!("User logged in");
    Ok(token)
}

pub async fn logout(State(pool): State<PgPool>,headers: HeaderMap) -> StatusCode {

    // reading the bearer token from the Authorization header
    let Some(token) = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
    else {
        return StatusCode::UNAUTHORIZED;
    };

    // deleting the session from the DB
    let Ok(res) = sqlx::query("DELETE FROM session WHERE token = $1")
        .bind(token)
        .execute(&pool)
        .await
    else {
        return StatusCode::INTERNAL_SERVER_ERROR;
    };

    // checking if a session row was actually deleted
    if res.rows_affected() == 0 {
        return StatusCode::UNAUTHORIZED;
    }
    // terminal logs and success status
    info!("User logged out");
    StatusCode::OK
}

pub async fn me( State(pool): State<PgPool>,headers: HeaderMap) -> Result<Json<Value>, StatusCode> {
    // reading the bearer token from the Authorization header
    let Some(token) = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
    else {
        return Err(StatusCode::UNAUTHORIZED);
    };

    // finding the user linked to this active unexpired session
    let (id, username): (Uuid, String) = sqlx::query_as(
        "SELECT u.id, u.username FROM session s JOIN users u ON u.id = s.user_id WHERE s.token = $1 AND s.expires_at > NOW()")
    .bind(token)
    .fetch_optional(&pool)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    .ok_or(StatusCode::UNAUTHORIZED)?;

    // terminal logs and returning user profile (200 OK)
    info!("Current user check: {username}");
    Ok(Json(json!({ "id": id, "username": username })))
}
  