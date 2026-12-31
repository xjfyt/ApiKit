#[tokio::main]
async fn main() -> std::process::ExitCode {
    match apikit_server::serve().await {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            std::process::ExitCode::FAILURE
        }
    }
}
