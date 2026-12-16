mod app;
mod handlers;

#[cfg(test)]
mod tests;

#[tokio::main]
pub async fn run() -> anyhow::Result<()> {
    app::run().await
}
