// The converted side: one case per process, `main <case>`. run.sh adds one function per case.
use crate::conv_runtime::{AppError, AppResult, Scope};
use crate::Writes::ConduitWrites;

// The verdict's error line, from the .NET name kept in the converted error.
fn kind(e: &AppError) -> String {
    let all = format!("{e:?}");
    if all.contains("BE-X") {
        return "refused".to_owned();
    }
    if e.kind == "RestException" {
        let errors: Vec<String> = e.value.as_deref().and_then(|v| v.as_object()).into_iter().flatten()
            .map(|(k, v)| {
                let said: Vec<&str> = v.as_array().into_iter().flatten().filter_map(|x| x.as_str()).collect();
                format!("{k}={}", said.join(";"))
            })
            .collect();
        return format!("RestException {} {}", e.status.as_u16(), errors.join(","));
    }
    ["DbUpdateConcurrencyException", "DbUpdateException", "InvalidOperationException"]
        .iter()
        .find(|name| all.contains(*name))
        .map_or(all.replace('\n', " "), |name| (*name).to_owned())
}

fn say(result: AppResult<String>) {
    match result {
        Ok(v) => println!("return: {v}\nerror: none"),
        Err(e) => println!("return: -\nerror: {}", kind(&e)),
    }
}

#[allow(dead_code)]
fn not_built() {
    println!("return: -\nerror: not built (driver does not compile)");
}
