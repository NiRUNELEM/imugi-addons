use std::env;

fn main() {
    let args: Vec<String> = env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("capabilities") => {
            println!("{{\"tool_id\":\"sample-addon\",\"version\":\"0.1.0\",\"cli_spec\":\"imugi-addon-v1\",\"has_gui\":false,\"engines\":[\"custom_json\"]}}");
        }
        Some("probe") => {
            println!("{{\"engine\":\"custom_json\",\"game_version\":\"1.0\"}}");
        }
        Some("build-patch") => {
            println!("{{\"event\":\"progress\",\"pct\":1.0,\"msg\":\"Staged sample output\"}}");
            println!("{{\"event\":\"done\",\"files\":0,\"summary\":\"OK\"}}");
        }
        _ => {
            eprintln!("Usage: sample-addon <capabilities|probe|build-patch>");
            std::process::exit(1);
        }
    }
}
