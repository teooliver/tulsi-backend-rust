mod common;

use chrono::{Duration, Utc};
use repositories::refresh_token_repository::{RefreshTokenRepository, RotateOutcome};

#[tokio::test]
async fn rotate_marks_the_old_token_used_and_stores_the_new_one() {
    let pool = common::setup_test_db().await;
    let user_id = common::make_user(&pool).await;
    let repo = RefreshTokenRepository::new(pool);
    repo.create(user_id, "old", Utc::now() + Duration::days(1))
        .await
        .unwrap();

    let outcome = repo
        .rotate("old", "new", Utc::now() + Duration::days(30))
        .await
        .unwrap();

    assert_eq!(outcome, RotateOutcome::Rotated { user_id });
    let old = repo.find_by_hash("old").await.unwrap().unwrap();
    assert!(old.used_at.is_some());
    assert!(old.revoked_at.is_none());
    let new = repo.find_by_hash("new").await.unwrap().unwrap();
    assert_eq!(new.user_id, user_id);
    assert!(new.used_at.is_none() && new.revoked_at.is_none());
}

#[tokio::test]
async fn rotate_rejects_an_expired_token() {
    let pool = common::setup_test_db().await;
    let user_id = common::make_user(&pool).await;
    let repo = RefreshTokenRepository::new(pool);
    repo.create(user_id, "expired", Utc::now() - Duration::seconds(1))
        .await
        .unwrap();

    let outcome = repo
        .rotate("expired", "new", Utc::now() + Duration::days(30))
        .await
        .unwrap();

    assert_eq!(outcome, RotateOutcome::Invalid);
    assert!(repo.find_by_hash("new").await.unwrap().is_none());
}

#[tokio::test]
async fn rotate_rejects_an_unknown_token() {
    let pool = common::setup_test_db().await;
    let repo = RefreshTokenRepository::new(pool);

    let outcome = repo
        .rotate("missing", "new", Utc::now() + Duration::days(30))
        .await
        .unwrap();

    assert_eq!(outcome, RotateOutcome::Invalid);
}

#[tokio::test]
async fn rotating_a_used_token_revokes_all_of_the_users_tokens() {
    let pool = common::setup_test_db().await;
    let user_id = common::make_user(&pool).await;
    let bystander = common::make_user(&pool).await;
    let repo = RefreshTokenRepository::new(pool);
    let later = Utc::now() + Duration::days(1);
    repo.create(user_id, "a", later).await.unwrap();
    repo.create(user_id, "other-session", later).await.unwrap();
    repo.create(bystander, "bystander", later).await.unwrap();
    repo.rotate("a", "b", later).await.unwrap();

    let outcome = repo.rotate("a", "c", later).await.unwrap();

    assert_eq!(outcome, RotateOutcome::Reused { user_id });
    for hash in ["b", "other-session"] {
        assert!(
            repo.find_by_hash(hash)
                .await
                .unwrap()
                .unwrap()
                .revoked_at
                .is_some(),
            "{hash}"
        );
    }
    assert!(repo.find_by_hash("c").await.unwrap().is_none());
    // Other users are untouched.
    assert!(
        repo.find_by_hash("bystander")
            .await
            .unwrap()
            .unwrap()
            .revoked_at
            .is_none()
    );
}

#[tokio::test]
async fn a_revoked_token_is_invalid_but_not_treated_as_reuse() {
    let pool = common::setup_test_db().await;
    let user_id = common::make_user(&pool).await;
    let repo = RefreshTokenRepository::new(pool);
    let later = Utc::now() + Duration::days(1);
    repo.create(user_id, "logged-out", later).await.unwrap();
    repo.create(user_id, "still-active", later).await.unwrap();
    assert!(repo.revoke("logged-out").await.unwrap());

    let outcome = repo.rotate("logged-out", "new", later).await.unwrap();

    assert_eq!(outcome, RotateOutcome::Invalid);
    assert!(
        repo.find_by_hash("still-active")
            .await
            .unwrap()
            .unwrap()
            .revoked_at
            .is_none()
    );
}

#[tokio::test]
async fn revoke_all_for_user_counts_active_tokens() {
    let pool = common::setup_test_db().await;
    let user_id = common::make_user(&pool).await;
    let repo = RefreshTokenRepository::new(pool);
    let later = Utc::now() + Duration::days(1);
    repo.create(user_id, "one", later).await.unwrap();
    repo.create(user_id, "two", later).await.unwrap();

    assert_eq!(repo.revoke_all_for_user(user_id).await.unwrap(), 2);
    assert_eq!(repo.revoke_all_for_user(user_id).await.unwrap(), 0);
}
