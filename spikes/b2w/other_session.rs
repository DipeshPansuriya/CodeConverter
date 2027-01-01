// Put over the converted OtherSession by run.sh: a real second session, run by the judge
// (B2W_EXEC is "judge.dll|engine|address").
use crate::conv_runtime::AppResult;

pub struct OtherSession;
impl OtherSession {
    #[allow(non_snake_case)]
    pub async fn Execute(sql: String) -> AppResult<()> {
        let exec = std::env::var("B2W_EXEC").expect("B2W_EXEC");
        let mut parts = exec.splitn(3, '|');
        let (judge, engine, address) = (parts.next(), parts.next(), parts.next());
        let ran = std::process::Command::new("dotnet")
            .args([judge.expect("judge"), "exec", engine.expect("engine"), address.expect("address"), &sql])
            .status();
        assert!(ran.is_ok_and(|s| s.success()), "the other session failed");
        Ok(())
    }
}
