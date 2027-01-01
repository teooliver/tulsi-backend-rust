pub mod estimate_json;
pub mod handlers;
mod migrations;
pub mod refresh_cookie;
pub mod routes;

use std::sync::Arc;

use axum::{Extension, Router, middleware, routing::get};
use metrics_exporter_prometheus::PrometheusHandle;
use sqlx::PgPool;
use tower_http::trace::TraceLayer;
use utoipa::OpenApi;
use utoipa_swagger_ui::SwaggerUi;

pub use migrations::run_migrations;

use auth::{JwtSecret, require_auth};
use cache::RedisCache;
use observability::{
    health_handler, livez_handler, metrics_handler, track_http_metrics, version_handler,
};
use repositories::board_repository::BoardRepository;
use repositories::column_repository::ColumnRepository;
use repositories::label_repository::LabelRepository;
use repositories::project_repository::ProjectRepository;
use repositories::refresh_token_repository::RefreshTokenRepository;
use repositories::saved_view_repository::SavedViewRepository;
use repositories::task_history_repository::TaskHistoryRepository;
use repositories::task_repository::TaskRepository;
use repositories::user_repository::UserRepository;
use routes::auth_routes::{auth_protected_routes, auth_routes};
use routes::board_routes::board_routes;
use routes::column_routes::column_routes;
use routes::label_routes::label_routes;
use routes::project_routes::project_routes;
use routes::saved_view_routes::saved_view_routes;
use routes::task_routes::task_routes;
use routes::user_routes::user_routes;

struct SecurityAddon;

impl utoipa::Modify for SecurityAddon {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        if let Some(components) = openapi.components.as_mut() {
            components.add_security_scheme(
                "bearer_auth",
                utoipa::openapi::security::SecurityScheme::Http(
                    utoipa::openapi::security::HttpBuilder::new()
                        .scheme(utoipa::openapi::security::HttpAuthScheme::Bearer)
                        .bearer_format("JWT")
                        .build(),
                ),
            );
        }
    }
}

#[derive(OpenApi)]
#[openapi(
    paths(
        handlers::auth_handler::register,
        handlers::auth_handler::login,
        handlers::auth_handler::refresh,
        handlers::auth_handler::logout,
        handlers::auth_handler::logout_all,
        handlers::auth_handler::me,
        handlers::user_handler::list_users,
        handlers::user_handler::get_user,
        handlers::user_handler::update_user,
        handlers::user_handler::delete_user,
        handlers::user_handler::list_user_tasks,
        handlers::project_handler::list_projects,
        handlers::project_handler::get_project,
        handlers::project_handler::create_project,
        handlers::project_handler::update_project,
        handlers::project_handler::delete_project,
        handlers::project_handler::list_project_tasks,
        handlers::board_handler::list_boards,
        handlers::board_handler::get_board,
        handlers::board_handler::create_board,
        handlers::board_handler::update_board,
        handlers::board_handler::delete_board,
        handlers::task_handler::list_tasks,
        handlers::task_handler::get_task,
        handlers::task_handler::get_task_by_reference,
        handlers::task_handler::create_task,
        handlers::task_handler::update_task,
        handlers::task_handler::delete_task,
        handlers::saved_view_handler::list_saved_views,
        handlers::saved_view_handler::get_saved_view,
        handlers::saved_view_handler::create_saved_view,
        handlers::saved_view_handler::update_saved_view,
        handlers::saved_view_handler::delete_saved_view,
        handlers::saved_view_handler::execute_saved_view,
        handlers::column_handler::list_board_columns,
        handlers::column_handler::get_column,
        handlers::column_handler::create_column,
        handlers::column_handler::update_column,
        handlers::column_handler::delete_column,
        handlers::column_handler::list_column_tasks,
        handlers::column_handler::move_task_to_column,
        handlers::label_handler::list_labels,
        handlers::label_handler::get_label,
        handlers::label_handler::create_label,
        handlers::label_handler::update_label,
        handlers::label_handler::delete_label,
        handlers::label_handler::list_task_labels,
        handlers::label_handler::attach_label_to_task,
        handlers::label_handler::detach_label_from_task,
        handlers::task_history_handler::get_task_history,
    ),
    components(schemas(
        models::auth::RegisterRequest,
        models::auth::LoginRequest,
        models::auth::AuthResponse,
        models::user::User,
        models::user::UpdateUser,
        models::project::Project,
        models::project::CreateProject,
        models::project::UpdateProject,
        models::board::Board,
        models::board::CreateBoard,
        models::board::UpdateBoard,
        models::estimate::Estimate,
        models::task::Task,
        models::task::ProjectTask,
        models::task::ProjectTaskPage,
        models::task::CreateTask,
        models::task::UpdateTask,
        models::saved_view::SavedViewResponse,
        models::saved_view::SavedViewFilters,
        models::saved_view::CreateSavedView,
        models::saved_view::UpdateSavedView,
        models::column::Column,
        models::column::CreateColumn,
        models::column::UpdateColumn,
        models::column::MoveTask,
        models::label::Label,
        models::label::CreateLabel,
        models::label::UpdateLabel,
        models::task_history::TaskHistory,
        models::task_history::TaskEventType,
    )),
    tags(
        (name = "Auth", description = "Authentication"),
        (name = "Users", description = "User management"),
        (name = "Projects", description = "Project management"),
        (name = "Boards", description = "Board management"),
        (name = "Tasks", description = "Task management"),
        (name = "Columns", description = "Column management"),
        (name = "Task History", description = "Task change history"),
        (name = "Saved Views", description = "Saved task filters"),
        (name = "Labels", description = "Label management and task associations"),
    ),
    modifiers(&SecurityAddon),
    info(
        title = "Tulsi API",
        version = "0.1.0",
        description = "Tulsi project management API"
    )
)]
struct ApiDoc;

/// Publicly known JWT signing secret for local development and tests. Anyone
/// can forge tokens with it, so release builds of the server refuse it
/// (`crates/server/src/required_setting.rs`).
pub const DEV_JWT_SECRET: &str = "dev-secret-change-me";

/// Auth settings the server binary reads from the environment.
#[derive(Clone, Debug)]
pub struct AuthConfig {
    /// Signs and verifies access tokens (`JWT_SECRET`).
    pub jwt_secret: String,
    /// Whether the `refresh_token` cookie gets the `Secure` attribute (`COOKIE_SECURE`).
    pub secure_cookies: bool,
    /// Whether `POST /auth/register` creates Users (`REGISTRATION_ENABLED`).
    /// When closed it answers 403; Log in and every other route are unchanged.
    pub registration_open: bool,
}

/// Public endpoints that production can turn off. Both are on by default, for
/// local development and the local Prometheus; the server binary reads
/// `METRICS_ENABLED` and `API_DOCS_ENABLED`. A turned-off endpoint answers like
/// any unknown path.
#[derive(Clone, Copy, Debug)]
pub struct ExposedEndpoints {
    /// `GET /metrics` (Prometheus).
    pub metrics: bool,
    /// `/swagger-ui` and `/api-docs/openapi.json`.
    pub api_docs: bool,
}

impl Default for ExposedEndpoints {
    fn default() -> Self {
        Self {
            metrics: true,
            api_docs: true,
        }
    }
}

pub fn build_app(
    pool: PgPool,
    cache: Option<RedisCache>,
    prometheus_handle: PrometheusHandle,
    auth_config: AuthConfig,
    exposed: ExposedEndpoints,
) -> Router {
    let jwt_secret = JwtSecret(auth_config.jwt_secret.into());
    let cookie_settings = refresh_cookie::CookieSettings {
        secure: auth_config.secure_cookies,
    };
    let registration = handlers::auth_handler::Registration {
        open: auth_config.registration_open,
    };
    let refresh_token_repo = Arc::new(RefreshTokenRepository::new(pool.clone()));

    let task_repo = Arc::new(TaskRepository::new(pool.clone(), cache.clone()));
    let task_history_repo = Arc::new(TaskHistoryRepository::new(pool.clone()));
    let project_repo = Arc::new(ProjectRepository::new(pool.clone(), cache.clone()));
    let board_repo = Arc::new(BoardRepository::new(pool.clone(), cache.clone()));
    let column_repo = Arc::new(ColumnRepository::new(pool.clone(), cache.clone()));
    let saved_view_repo = Arc::new(SavedViewRepository::new(pool.clone(), cache.clone()));
    let label_repo = Arc::new(LabelRepository::new(pool.clone(), cache.clone()));
    let user_repo = Arc::new(UserRepository::new(pool.clone(), cache));

    let mut public_routes = Router::new()
        .route("/livez", get(livez_handler))
        .route("/version", get(version_handler))
        .route("/health", get(health_handler).with_state(pool))
        .merge(auth_routes(user_repo.clone()));
    if exposed.api_docs {
        public_routes = public_routes
            .merge(SwaggerUi::new("/swagger-ui").url("/api-docs/openapi.json", ApiDoc::openapi()));
    }
    if exposed.metrics {
        public_routes = public_routes.route(
            "/metrics",
            get(metrics_handler).with_state(prometheus_handle),
        );
    }

    let protected_routes = Router::new()
        .merge(task_routes(task_repo))
        .merge(project_routes(project_repo))
        .merge(board_routes(board_repo))
        .merge(column_routes(column_repo))
        .merge(saved_view_routes(saved_view_repo))
        .merge(label_routes(label_repo))
        .merge(user_routes(user_repo.clone()))
        .merge(auth_protected_routes(user_repo))
        .layer(middleware::from_fn(require_auth))
        .layer(Extension(task_history_repo));

    Router::new()
        .merge(public_routes)
        .merge(protected_routes)
        .layer(Extension(jwt_secret))
        .layer(Extension(refresh_token_repo))
        .layer(Extension(cookie_settings))
        .layer(Extension(registration))
        .layer(middleware::from_fn(track_http_metrics))
        .layer(TraceLayer::new_for_http())
}
