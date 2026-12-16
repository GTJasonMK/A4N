use super::tokens::issue_auth_result;
use super::{
    AuthResult, ChangePasswordInput, LoginInput, RegisterInput, UpdateProfileInput, UserSummary,
};
use crate::AppState;
use a4n_error::AppError;

#[derive(Clone)]
pub struct BootstrapAdmin {
    username: String,
    email: String,
    password: String,
}

impl std::fmt::Debug for BootstrapAdmin {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("BootstrapAdmin")
            .finish_non_exhaustive()
    }
}

impl BootstrapAdmin {
    pub fn from_env() -> Result<Option<Self>, AppError> {
        use a4n_config::optional_non_empty_env_string;

        let username = optional_non_empty_env_string("A4N_BOOTSTRAP_ADMIN_USERNAME")?;
        let email = optional_non_empty_env_string("A4N_BOOTSTRAP_ADMIN_EMAIL")?;
        let password = optional_non_empty_env_string("A4N_BOOTSTRAP_ADMIN_PASSWORD")?;
        match (username, email, password) {
            (None, None, None) => Ok(None),
            (Some(username), Some(email), Some(password)) => Ok(Some(Self { username, email, password })),
            _ => Err(AppError::ConfigError(
                "A4N_BOOTSTRAP_ADMIN_USERNAME、A4N_BOOTSTRAP_ADMIN_EMAIL、A4N_BOOTSTRAP_ADMIN_PASSWORD 必须同时设置"
                    .into(),
            )),
        }
    }

    pub fn credentials(&self) -> (&str, &str, &str) {
        (&self.username, &self.email, &self.password)
    }
}

pub async fn get_current_user(state: &AppState, user_id: i64) -> Result<UserSummary, AppError> {
    state.auth_read_application().current_user(user_id).await
}

pub async fn require_existing_user_or_bootstrap_admin(
    state: &AppState,
    bootstrap: Option<(&str, &str, &str)>,
) -> Result<(), AppError> {
    state
        .auth_mutation_application()
        .require_existing_user_or_bootstrap_admin(bootstrap)
        .await
}

pub async fn register_user(
    state: &AppState,
    input: RegisterInput,
    user_agent: Option<&str>,
) -> Result<AuthResult, AppError> {
    let user = state
        .auth_mutation_application()
        .register_user(input)
        .await?;
    issue_auth_result(state, user, user_agent).await
}

pub async fn login_user(
    state: &AppState,
    input: LoginInput,
    user_agent: Option<&str>,
) -> Result<AuthResult, AppError> {
    let user = state.auth_mutation_application().login_user(input).await?;
    issue_auth_result(state, user, user_agent).await
}

pub async fn oauth2_callback_login(
    state: &AppState,
    input: crate::actions::oauth::OAuth2CallbackInput,
    user_agent: Option<&str>,
) -> Result<AuthResult, AppError> {
    let user = oauth2_callback_user(state, input).await?;
    issue_auth_result(state, user, user_agent).await
}

async fn oauth2_callback_user(
    state: &AppState,
    input: crate::actions::oauth::OAuth2CallbackInput,
) -> Result<UserSummary, AppError> {
    crate::actions::oauth::oauth2_login_user(state, input).await
}

pub async fn update_user_profile(
    state: &AppState,
    user_id: i64,
    input: UpdateProfileInput,
) -> Result<UserSummary, AppError> {
    if input.is_empty() {
        return Err(AppError::InvalidArgument(
            "更新用户资料至少需要一个字段".to_string(),
        ));
    }
    state
        .auth_mutation_application()
        .update_profile(user_id, input)
        .await
}

pub async fn change_user_password(
    state: &AppState,
    user_id: i64,
    input: ChangePasswordInput,
) -> Result<(), AppError> {
    state
        .auth_mutation_application()
        .change_password(user_id, input)
        .await
}
