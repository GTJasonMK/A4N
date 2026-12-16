mod app;
mod handlers;
mod protocol;
mod qdrant;

#[cfg(test)]
mod tests;

#[tokio::main]
pub async fn run() -> anyhow::Result<()> {
    app::run().await
}
