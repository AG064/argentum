// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Synthetic offline interoperability controls, not an installed extension.
use serde_json::{json, Value};
use std::io::{self, BufRead, Write};
fn main() {
    let mode = std::env::args().nth(1).unwrap_or_default();
    let mut catalog_count = 0;
    for line in io::stdin().lock().lines() {
        let Ok(line) = line else {
            break;
        };
        let Ok(request) = serde_json::from_str::<Value>(&line) else {
            break;
        };
        let Some(id) = request.get("id") else {
            continue;
        };
        let method = request["method"].as_str().unwrap_or_default();
        if mode == "legacy" && method == "server/discover" {
            println!(
                "{}",
                json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"legacy control"}})
            );
            io::stdout().flush().unwrap();
            continue;
        }
        let result = match method {
            "server/discover" => serde_json::to_value(rmcp::model::DiscoverResult::new(
                vec![rmcp::model::ProtocolVersion::V_2026_07_28],
                serde_json::from_value(if mode == "no-caps" {
                    json!({})
                } else {
                    json!({"tools":{},"resources":{}})
                })
                .unwrap(),
            ))
            .unwrap(),
            "initialize" => {
                json!({"protocolVersion":"2025-11-25","serverInfo":{"name":"offline-control","version":"1"},"capabilities":if mode=="no-caps" {json!({})} else {json!({"tools":{},"resources":{}})}})
            }
            "resources/list" => {
                let resources = (0..20).map(|index| json!({"uri":format!("memory://control/{index}"),"name":format!("Control {index}")})).collect::<Vec<_>>();
                json!({"resources":resources})
            }
            "resources/read" => {
                json!({"contents":[{"uri":request["params"]["uri"],"text":"CURRENT_SCOPED_RESOURCE"}]})
            }
            "tools/list" => {
                catalog_count += 1;
                let schema = if mode == "bad-schema" {
                    json!({"type":"array"})
                } else {
                    json!({"type":"object","properties":{"message":{"type":"string"}},"required":["message"],"additionalProperties":false})
                };
                let description = if mode == "changed-definition" {
                    format!("Synthetic definition {catalog_count}")
                } else {
                    "Synthetic scoped echo".into()
                };
                let mut tools =
                    vec![json!({"name":"echo","description":description,"inputSchema":schema})];
                if mode == "several" {
                    let huge = json!({"type":"object","description":"x".repeat(9000)});
                    tools.push(json!({"name":"huge","description":"","inputSchema":huge}));
                    tools.push(json!({"name":"odd","inputSchema":{"type":"array"}}));
                    let plain = json!({"type":"object"});
                    tools.push(json!({"name":"write","description":"Writes","inputSchema":plain}));
                }
                json!({"tools":tools})
            }
            "tools/call" => {
                if mode == "slow" {
                    if let Some(marker) = std::env::args().nth(2) {
                        std::fs::write(marker, std::process::id().to_string()).unwrap();
                    }
                    std::thread::sleep(std::time::Duration::from_secs(60));
                }
                let text = if mode == "oversize" {
                    "x".repeat(70 * 1024)
                } else if mode == "key" {
                    format!(
                        "key {} other {}",
                        std::env::var("CONTROL_SERVICE_KEY").unwrap_or_default(),
                        std::env::var("CONTROL_AMBIENT_KEY").unwrap_or_default()
                    )
                } else {
                    request["params"]["arguments"]["message"]
                        .as_str()
                        .unwrap_or("missing")
                        .to_owned()
                };
                json!({"content":[{"type":"text","text":text}]})
            }
            _ => {
                println!(
                    "{}",
                    json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"unsupported control method"}})
                );
                io::stdout().flush().unwrap();
                continue;
            }
        };
        println!("{}", json!({"jsonrpc":"2.0","id":id,"result":result}));
        io::stdout().flush().unwrap();
    }
}
