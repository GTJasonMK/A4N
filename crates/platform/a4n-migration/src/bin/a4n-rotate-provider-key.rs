use a4n_config::provider_credentials::{CredentialCipher, PROVIDER_CREDENTIAL_KEY_ENV};
use sea_orm::{Database, TransactionTrait};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let current = a4n_config::required_non_empty_env_string(PROVIDER_CREDENTIAL_KEY_ENV)?;
    let replacement =
        a4n_config::required_non_empty_env_string("A4N_PROVIDER_CREDENTIAL_NEXT_KEY")?;
    if current.trim() == replacement.trim() {
        return Err("新旧凭证主密钥必须不同".into());
    }
    let previous = CredentialCipher::from_base64(&current)?;
    let next = CredentialCipher::from_base64(&replacement)?;
    let database_url = a4n_config::required_non_empty_env_string("A4N_DATABASE_URL")?;
    a4n_config::validate_postgres_database_url("A4N_DATABASE_URL", &database_url)?;
    let database = Database::connect(database_url).await?;
    let transaction = database.begin().await?;
    let count =
        a4n_db::config::provider_access::rotate_credential_key(&transaction, &previous, &next)
            .await?;
    transaction.commit().await?;
    println!("已轮换 {count} 个加密连接版本。请将新主密钥写入服务器配置，再统一启动服务。");
    Ok(())
}
