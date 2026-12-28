/// Integration tests for admin registration, email verification, and login.
mod common;

use common::*;
use reqwest::Method;
use serde_json::{Value, json};

#[tokio::test]
async fn login_all_roles() {
    let app = spawn().await;
    let owner = app.setup(false).await;
    let c = client();

    // Test owner login
    let (s, _) = send(
        &c,
        Method::POST,
        app.url("/auth/login"),
        json!({
            "email": "owner@example.com",
            "password": "password123"
        }),
    )
    .await;
    assert_eq!(s, 200, "Owner login should succeed");

    // Test member login (created via /users)
    let (_member_client, _) = app.user(&owner, "Test Member", "member@example.com", "member").await;
    let (s2, _) = send(
        &c,
        Method::POST,
        app.url("/auth/login"),
        json!({
            "email": "member@example.com",
            "password": "password123"
        }),
    )
    .await;
    assert_eq!(s2, 200, "Member login should succeed");

    // Test guest login
    let (_guest_client, _) = app.user(&owner, "Test Guest", "guest@example.com", "guest").await;
    let (s3, _) = send(
        &c,
        Method::POST,
        app.url("/auth/login"),
        json!({
            "email": "guest@example.com",
            "password": "password123"
        }),
    )
    .await;
    assert_eq!(s3, 200, "Guest login should succeed");
}

#[tokio::test]
async fn registration_verification_resend_and_edge_cases() {
    let app = spawn_with(|c| {
        c.smtp_url = Some("smtp://127.0.0.1:9".into());
        c.base_url = "https://pms-43ij.onrender.com".into();
        c.mail_from = "PMS <noreply@example.com>".into();
    })
    .await;
    let _owner = app.setup(false).await;
    let c = client();

    // 1. Register a new account
    let (status, body) = send(
        &c,
        Method::POST,
        app.url("/auth/register"),
        json!({
            "name": "Test User",
            "email": "verifyuser@acme.test",
            "password": "Password123!",
            "confirmPassword": "Password123!"
        }),
    )
    .await;
    assert_eq!(status, 201, "Registration should succeed: {body}");
    assert_eq!(body["ok"], true);
    assert_eq!(body["verificationRequired"], true);
    assert_eq!(body["emailed"], true);
    // Token must never be exposed in the registration response
    assert!(body.get("token").is_none() && body.get("inviteUrl").is_none(), "response must not leak token: {body}");

    // Unverified user cannot log in
    let (s, _) = send(&c, Method::POST, app.url("/auth/login"), json!({"email": "verifyuser@acme.test", "password": "Password123!"})).await;
    assert_eq!(s, 403, "Unverified account cannot log in");

    // Confirm verification email was queued with the exact HTTPS base URL
    let first_body: String = sqlx::query_scalar(
        "SELECT body_text FROM mail_outbox WHERE lower(to_address) = 'verifyuser@acme.test' AND purpose = 'verify' ORDER BY created_at DESC LIMIT 1",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    let first_url = first_body.lines().find(|l| l.starts_with("https://pms-43ij.onrender.com/verify-email?token=")).expect("HTTPS verification URL missing");
    let first_token = first_url.split("token=").nth(1).unwrap().trim().to_string();
    assert!(!first_token.is_empty());

    // 2. Invalid and empty tokens fail cleanly
    let (s, _) = send(&c, Method::POST, app.url("/auth/verify-email"), json!({"token": ""})).await;
    assert_eq!(s, 400);
    let (s, _) = send(&c, Method::POST, app.url("/auth/verify-email"), json!({"token": "does-not-exist"})).await;
    assert_eq!(s, 400);

    // 3. Resend generates a new valid token and invalidates the old one
    let (s, _) = send(&c, Method::POST, app.url("/auth/resend-verification"), json!({"email": "verifyuser@acme.test"})).await;
    assert_eq!(s, 204);
    let mail_count: i64 = sqlx::query_scalar("SELECT count(*) FROM mail_outbox WHERE lower(to_address) = 'verifyuser@acme.test' AND purpose = 'verify'")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(mail_count, 2);

    let second_body: String = sqlx::query_scalar(
        "SELECT body_text FROM mail_outbox WHERE lower(to_address) = 'verifyuser@acme.test' AND purpose = 'verify' ORDER BY created_at DESC LIMIT 1",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    let second_url =
        second_body.lines().find(|l| l.starts_with("https://pms-43ij.onrender.com/verify-email?token=")).expect("resent HTTPS verification URL missing");
    let second_token = second_url.split("token=").nth(1).unwrap().trim().to_string();
    assert_ne!(first_token, second_token);

    // Old token no longer works
    let (s, _) = send(&c, Method::POST, app.url("/auth/verify-email"), json!({"token": first_token})).await;
    assert_eq!(s, 400, "old token should be invalidated after resend");

    // 4. Expired token fails
    sqlx::query("UPDATE user_links SET expires_at = now() - interval '1 minute' WHERE kind = 'verify'").execute(&app.state.db).await.unwrap();
    let (s, _) = send(&c, Method::POST, app.url("/auth/verify-email"), json!({"token": second_token})).await;
    assert_eq!(s, 400, "expired token should fail");

    // 5. Request a fresh link after expiry, verify, and confirm reuse fails
    let (s, _) = send(&c, Method::POST, app.url("/auth/resend-verification"), json!({"email": "verifyuser@acme.test"})).await;
    assert_eq!(s, 204);
    let third_body: String = sqlx::query_scalar(
        "SELECT body_text FROM mail_outbox WHERE lower(to_address) = 'verifyuser@acme.test' AND purpose = 'verify' ORDER BY created_at DESC LIMIT 1",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    let third_token = third_body
        .lines()
        .find(|l| l.starts_with("https://pms-43ij.onrender.com/verify-email?token="))
        .unwrap()
        .split("token=")
        .nth(1)
        .unwrap()
        .trim()
        .to_string();
    let (s, body) = send(&c, Method::POST, app.url("/auth/verify-email"), json!({"token": format!("  {third_token}  ")})).await;
    assert_eq!(s, 200, "fresh token should verify account: {body}");
    assert_eq!(body["ok"], true);

    // Reusing the token fails
    let (s, _) = send(&c, Method::POST, app.url("/auth/verify-email"), json!({"token": third_token})).await;
    assert_eq!(s, 400, "used token must not work again");

    // Verified account can now log in
    let (s, _) = send(&c, Method::POST, app.url("/auth/login"), json!({"email": "verifyuser@acme.test", "password": "Password123!"})).await;
    assert_eq!(s, 200, "Verified account should be able to log in");

    // 6. Already-verified account requesting resend returns 204 and queues no extra email
    let (s, _) = send(&c, Method::POST, app.url("/auth/resend-verification"), json!({"email": "verifyuser@acme.test"})).await;
    assert_eq!(s, 204);
    let mail_count_after: i64 = sqlx::query_scalar("SELECT count(*) FROM mail_outbox WHERE lower(to_address) = 'verifyuser@acme.test' AND purpose = 'verify'")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(mail_count_after, 3, "already-verified account must not queue another verification email");

    // 7. Duplicate registration of verified account is rejected with 409
    let (s, _) = send(
        &c,
        Method::POST,
        app.url("/auth/register"),
        json!({
            "name": "Test User 2",
            "email": "verifyuser@acme.test",
            "password": "Password123!",
            "confirmPassword": "Password123!"
        }),
    )
    .await;
    assert_eq!(s, 409, "duplicate verified email must be rejected");
}

#[tokio::test]
async fn resend_without_smtp_fails_without_destroying_token() {
    let app = spawn().await;
    let owner = app.setup(false).await;
    let c = client();

    // Register without SMTP configured: user is pending, emailed is false
    let (s, body) = send(
        &c,
        Method::POST,
        app.url("/auth/register"),
        json!({
            "name": "No Mail User",
            "email": "nomail@acme.test",
            "password": "Password123!",
            "confirmPassword": "Password123!"
        }),
    )
    .await;
    assert_eq!(s, 201);
    assert_eq!(body["emailed"], false);

    // Admin generates a valid verification link
    let (_, users) = send(&owner, Method::GET, app.url("/users"), Value::Null).await;
    let uid = users.as_array().unwrap().iter().find(|u| u["email"] == "nomail@acme.test").unwrap()["id"].as_str().unwrap().to_string();
    let (s, link_body) = send(&owner, Method::POST, app.url(&format!("/users/{uid}/verification-link")), Value::Null).await;
    assert_eq!(s, 200);
    assert_eq!(link_body["emailed"], false);
    let token = link_body["url"].as_str().unwrap().split("token=").nth(1).unwrap().to_string();

    // Resend without SMTP must return 400 and keep the existing token valid
    let (s, err) = send(&c, Method::POST, app.url("/auth/resend-verification"), json!({"email": "nomail@acme.test"})).await;
    assert_eq!(s, 400, "resend without SMTP must fail loudly: {err}");

    let (s, _) = send(&c, Method::POST, app.url("/auth/verify-email"), json!({"token": token})).await;
    assert_eq!(s, 200, "existing verification link must remain valid after failed resend");
}

#[tokio::test]
async fn admin_invitation_lifecycle_and_security() {
    let app = spawn_with(|c| {
        c.smtp_url = Some("smtp://127.0.0.1:9".into());
        c.base_url = "https://pms-43ij.onrender.com".into();
        c.mail_from = "PMS <noreply@example.com>".into();
    })
    .await;
    let owner = app.setup(false).await;
    let (member, _) = app.user(&owner, "Regular Member", "reg@acme.test", "member").await;

    // Non-admins cannot create accounts
    let (s, _) = send(&member, Method::POST, app.url("/users"), json!({"name": "Nope", "email": "nope@acme.test"})).await;
    assert_eq!(s, 403);

    // Admins cannot set passwords for new accounts
    let (s, err) = send(&owner, Method::POST, app.url("/users"), json!({"name": "Blocked", "email": "blocked@acme.test", "password": "Password123!"})).await;
    assert_eq!(s, 400, "admin password must be rejected: {err}");

    // 1. Admin creates invited user (no password)
    let (s, body) = send(&owner, Method::POST, app.url("/users"), json!({"name": "Invited Alice", "email": "alice@acme.test", "role": "member"})).await;
    assert_eq!(s, 201, "create invited user failed: {body}");
    assert_eq!(body["status"], "invited");
    assert_eq!(body["emailed"], true);
    assert!(body.get("inviteUrl").is_none() && body.get("invitation").is_none() && body.get("token").is_none(), "must not leak token: {body}");
    let uid = body["id"].as_str().unwrap().to_string();

    // Pending account has no password hash and is not verified
    let (status, has_pw, verified): (String, bool, bool) =
        sqlx::query_as("SELECT status, password_hash IS NOT NULL, email_verified_at IS NOT NULL FROM users WHERE id = $1::uuid")
            .bind(&uid)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!((status.as_str(), has_pw, verified), ("invited", false, false));

    // Pending invited user cannot log in
    let anon = client();
    let (s, _) = send(&anon, Method::POST, app.url("/auth/login"), json!({"email": "alice@acme.test", "password": "Password123!"})).await;
    assert_eq!(s, 403);

    // 2. Invitation email queued with HTTPS URL; token stored hashed (not plaintext)
    let mail_one: String = sqlx::query_scalar(
        "SELECT body_text FROM mail_outbox WHERE lower(to_address) = 'alice@acme.test' AND purpose = 'invite' ORDER BY created_at DESC LIMIT 1",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    let url_one = mail_one.lines().find(|l| l.starts_with("https://pms-43ij.onrender.com/welcome?token=")).expect("HTTPS invite URL missing");
    let token_one = url_one.split("token=").nth(1).unwrap().trim().to_string();
    let raw_match: i64 =
        sqlx::query_scalar("SELECT count(*) FROM user_links WHERE token_hash = $1").bind(token_one.as_bytes()).fetch_one(&app.state.db).await.unwrap();
    assert_eq!(raw_match, 0, "raw token must never be stored in DB");

    // 3. Open invitation info
    let (s, info) = send(&anon, Method::GET, app.url(&format!("/auth/link?token={token_one}")), Value::Null).await;
    assert_eq!(s, 200, "{info}");
    assert_eq!(info["kind"], "invite");
    assert_eq!(info["email"], "alice@acme.test");
    assert_eq!(info["role"], "member");

    // Invalid and empty tokens rejected
    assert_eq!(send(&anon, Method::GET, app.url("/auth/link?token="), Value::Null).await.0, 400);
    assert_eq!(send(&anon, Method::GET, app.url("/auth/link?token=invalid-token"), Value::Null).await.0, 400);

    // 4. Resend replaces token without exposing it
    let (s, resent) = send(&owner, Method::POST, app.url(&format!("/users/{uid}/invitation/resend")), Value::Null).await;
    assert_eq!(s, 200, "{resent}");
    assert_eq!(resent["emailed"], true);
    assert!(resent.get("inviteUrl").is_none() && resent.get("token").is_none(), "resend must not leak token: {resent}");

    let mail_two: String = sqlx::query_scalar(
        "SELECT body_text FROM mail_outbox WHERE lower(to_address) = 'alice@acme.test' AND purpose = 'invite' ORDER BY created_at DESC LIMIT 1",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    let token_two =
        mail_two.lines().find(|l| l.starts_with("https://pms-43ij.onrender.com/welcome?token=")).unwrap().split("token=").nth(1).unwrap().trim().to_string();
    assert_ne!(token_one, token_two);

    // Old token invalidated after resend
    assert_eq!(send(&anon, Method::GET, app.url(&format!("/auth/link?token={token_one}")), Value::Null).await.0, 400);

    // 5. Expired token rejected
    sqlx::query("UPDATE user_links SET expires_at = now() - interval '1 minute' WHERE user_id = $1::uuid AND kind = 'invite'")
        .bind(&uid)
        .execute(&app.state.db)
        .await
        .unwrap();
    assert_eq!(send(&anon, Method::GET, app.url(&format!("/auth/link?token={token_two}")), Value::Null).await.0, 400);

    // 6. Resend again, reject weak & mismatched passwords, then accept atomically
    assert_eq!(send(&owner, Method::POST, app.url(&format!("/users/{uid}/invitation/resend")), Value::Null).await.0, 200);
    let mail_three: String = sqlx::query_scalar(
        "SELECT body_text FROM mail_outbox WHERE lower(to_address) = 'alice@acme.test' AND purpose = 'invite' ORDER BY created_at DESC LIMIT 1",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    let token_three =
        mail_three.lines().find(|l| l.starts_with("https://pms-43ij.onrender.com/welcome?token=")).unwrap().split("token=").nth(1).unwrap().trim().to_string();

    assert_eq!(
        send(&anon, Method::POST, app.url("/auth/link"), json!({"token": token_three, "password": "onlyletters", "confirmPassword": "onlyletters"})).await.0,
        400,
        "weak password must be rejected"
    );
    assert_eq!(
        send(&anon, Method::POST, app.url("/auth/link"), json!({"token": token_three, "password": "Password123!", "confirmPassword": "Different123!"})).await.0,
        400,
        "mismatched confirmPassword must be rejected"
    );

    let (s, accepted) = send(
        &anon,
        Method::POST,
        app.url("/auth/link"),
        json!({"token": format!("  {token_three}  "), "password": "Password123!", "confirmPassword": "Password123!"}),
    )
    .await;
    assert_eq!(s, 200, "accepting invitation failed: {accepted}");

    // Token cannot be reused
    assert_eq!(
        send(&client(), Method::POST, app.url("/auth/link"), json!({"token": token_three, "password": "Password456!", "confirmPassword": "Password456!"}))
            .await
            .0,
        400,
        "reused invitation token must be rejected"
    );

    // Account is now active and verified, and can log in with the new password
    let (status, verified): (String, bool) =
        sqlx::query_as("SELECT status, email_verified_at IS NOT NULL FROM users WHERE id = $1::uuid").bind(&uid).fetch_one(&app.state.db).await.unwrap();
    assert_eq!((status.as_str(), verified), ("active", true));
    let login_client = client();
    let (s, _) = send(&login_client, Method::POST, app.url("/auth/login"), json!({"email": "alice@acme.test", "password": "Password123!"})).await;
    assert_eq!(s, 200, "activated user must be able to log in");
}

#[tokio::test]
async fn admin_invitation_without_smtp_stays_invited_and_preserves_token() {
    let app = spawn().await;
    let owner = app.setup(false).await;
    let (s, body) = send(&owner, Method::POST, app.url("/users"), json!({"name": "No Mail Bob", "email": "bob@acme.test"})).await;
    assert_eq!(s, 201, "{body}");
    assert_eq!(body["status"], "invited");
    assert_eq!(body["emailed"], false);
    assert!(body["mailError"].as_str().is_some_and(|m| !m.is_empty()), "{body}");
    assert!(body.get("inviteUrl").is_none() && body.get("token").is_none(), "{body}");
    let uid = body["id"].as_str().unwrap().to_string();

    let before: Vec<u8> =
        sqlx::query_scalar("SELECT token_hash FROM user_links WHERE user_id = $1::uuid AND kind = 'invite'").bind(&uid).fetch_one(&app.state.db).await.unwrap();

    // Resend fails cleanly without SMTP and does not delete or replace the token hash
    let (s, err) = send(&owner, Method::POST, app.url(&format!("/users/{uid}/invitation/resend")), Value::Null).await;
    assert_eq!(s, 400, "{err}");
    let after: Vec<u8> =
        sqlx::query_scalar("SELECT token_hash FROM user_links WHERE user_id = $1::uuid AND kind = 'invite'").bind(&uid).fetch_one(&app.state.db).await.unwrap();
    assert_eq!(before, after, "failed resend without SMTP must keep existing invitation token intact");

    // Account must remain invited (never auto-activated)
    let status: String = sqlx::query_scalar("SELECT status FROM users WHERE id = $1::uuid").bind(&uid).fetch_one(&app.state.db).await.unwrap();
    assert_eq!(status, "invited");
}
