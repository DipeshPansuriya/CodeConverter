//! Way (a): SQL text written at conversion time, thin drivers. `b2s-thin <engine> <out file>`.
mod db;
mod repo;

use b2s_common::Engine;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let engine = Engine::parse(&args[1]);
    let db = db::Db::connect(engine, &engine.address()).await.map_err(|e| format!("{e:?}"))?;
    let lines = b2s_common::run(&repo::Thin(db)).await.map_err(|e| format!("{e:?}"))?;
    std::fs::write(&args[2], lines.join("\n") + "\n")?;
    Ok(())
}
