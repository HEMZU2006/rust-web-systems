use axum::{Json, extract::State, http::{HeaderMap, StatusCode}};
use serde::Deserialize;
use serde_json::{Value, json};
use tracing::{error,info};
use sqlx::PgPool;
use uuid::Uuid;
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier};
use rand::Rng;
use sha2::{Digest, Sha256};



#[derive(Deserialize)]
pub struct AuthInput {
    username: String,
    password: String,
}

#[derive(Deserialize)]
pub struct AmountInput {
    pub amount: i64,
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

    (user.chars().count() > 2 && user.chars().count() < 11) && // user charecters between 3 and 10
    (password.chars().count() > 7 && password.chars().count() < 19) && // password charecters between 8 and 18
    (user != password && !user.is_empty() && !password.is_empty()) //user != password and both should not be empty
}

pub fn gen_session_token()-> String{
    let mut bytes = [0u8; 32];
    rand::rng().fill_bytes(&mut bytes); 
    hex::encode(bytes)
}

pub fn hash_session_token(raw_token: &str) -> String {
    let digest = Sha256::digest(raw_token.as_bytes());
    hex::encode(digest)
}

//Endpoint handlers
pub async fn register(State(pool):State<PgPool>,Json(input): Json<AuthInput>) -> StatusCode {

    // setting up variables
    let username = input.username.trim();
    let password = &input.password;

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
      if !verify_password(&input.password, &stored_hash) {
        return Err(StatusCode::UNAUTHORIZED);
    }

    // generating a new unique session token
    let token = gen_session_token();
    let token_hash = hash_session_token(&token);

    sqlx::query("INSERT INTO session (token, user_id, expires_at) VALUES ($1, $2, NOW() + INTERVAL '1 day')")
    .bind(&token_hash)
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

    let token_hash = hash_session_token(token);

    // deleting the session from the DB
    let Ok(res) = sqlx::query("DELETE FROM session WHERE token = $1")
        .bind(token_hash)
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

    let token_hash = hash_session_token(token);

    // finding the user linked to this active unexpired session
    let (id, username): (Uuid, String) = sqlx::query_as(
        "SELECT u.id, u.username FROM session s JOIN users u ON u.id = s.user_id WHERE s.token = $1 AND s.expires_at > NOW()")
    .bind(token_hash)
    .fetch_optional(&pool)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    .ok_or(StatusCode::UNAUTHORIZED)?;

    // terminal logs and returning user profile (200 OK)
    info!("Current user check: {username}");
    Ok(Json(json!({ "id": id, "username": username })))  
}
  


  // new lab3 handlers over here 
pub async fn get_counter(State(pool): State<PgPool>) -> Result<Json<Value>, StatusCode> {
    let value: i64 = sqlx::query_scalar("SELECT value FROM counters WHERE id = 'default'")
        .fetch_one(&pool)
        .await
        .map_err(|e| {
            error!("Database error fetching counter: {e}");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;

    info!("Counter value fetched: {value}");
    Ok(Json(json!({ "value": value })))
}

pub async fn increment(State(pool): State<PgPool>, body : String)-> Result<Json<Value>, StatusCode>{
    let amount = if body.trim().is_empty(){
        1
    }else {
         serde_json::from_str::<AmountInput>(&body)
            .map_err(|_| StatusCode::BAD_REQUEST)?
            .amount
    };
     let value: i64 = sqlx::query_scalar(
        "UPDATE counters SET value = value + $1, updated_at = NOW() WHERE id = 'default' RETURNING value",
    )
    .bind(amount)
    .fetch_one(&pool)
    .await
    .map_err(|e| {
        error!("Database error incrementing counter: {e}");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    info!("Counter incremented by {amount} -> {value}");
    Ok(Json(json!({ "value": value })))
} 

pub async fn decrement(State(pool): State<PgPool>, body : String)-> Result<Json<Value>, StatusCode>{
    let amount = if body.trim().is_empty(){
        1
    }else {
         serde_json::from_str::<AmountInput>(&body)
            .map_err(|_| StatusCode::BAD_REQUEST)?
            .amount
    };
     let value: i64 = sqlx::query_scalar(
        "UPDATE counters SET value = value - $1, updated_at = NOW() WHERE id = 'default' RETURNING value",
    )
    .bind(amount)
    .fetch_one(&pool)
    .await
    .map_err(|e| {
        error!("Database error incrementing counter: {e}");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    info!("Counter incremented by {amount} -> {value}");
    Ok(Json(json!({ "value": value })))
} 

pub async fn reset(State(pool): State<PgPool>)-> Result<Json<Value>, StatusCode>{
    let value: i64 = sqlx::query_scalar(
        "UPDATE counters SET value = 0, updated_at = NOW() WHERE id = 'default' RETURNING value",
    )
    .fetch_one(&pool)
    .await
    .map_err(|e| {
        error!("Database error resetting counter: {e}");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    info!("Counter reset -> {value}");
    Ok(Json(json!({ "value": value })))
}
