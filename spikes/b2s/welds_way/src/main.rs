//! Way (b): welds 0.5.5. `b2s-welds <engine> <out file>`. Built for one engine per binary.
//! With `B2S_WELDS_SAVE=1` changed rows are written with welds' own `save()`.
mod conv;
mod models;
mod repo;

use b2s_common::Engine;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let engine = Engine::parse(&args[1]);
    let repo = repo::Welds::connect(engine, &engine.address()).await.map_err(|e| format!("{e:?}"))?;
    let lines = b2s_common::run(&repo).await.map_err(|e| format!("{e:?}"))?;
    std::fs::write(&args[2], lines.join("\n") + "\n")?;
    Ok(())
}
