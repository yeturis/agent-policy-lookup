use std::{error::Error, sync::Arc};

use business_policy_lookup::{Corpus, Query};
use chrono::Utc;
use rmcp::{
    ErrorData, ServerHandler, ServiceExt,
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    model::{CallToolResult, ServerCapabilities, ServerConfig},
    tool, tool_handler, tool_router,
};

#[derive(Clone)]
struct PolicyLookup {
    corpus: Arc<Corpus>,
    tool_router: ToolRouter<Self>,
}

#[tool_router]
impl PolicyLookup {
    #[tool(
        description = "Look up which company policy applies to an expense for a team, region and date. Use for questions like 'Can I expense this meal?', 'What's the reimbursement cap?', or 'Which policy applied at the time?'. The demo handles domestic meal expense limits (topic: domestic-meal-expense). Returns the controlling source or an unresolved conflict, not approval.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    async fn resolve_applicable_policy(
        &self,
        Parameters(query): Parameters<Query>,
    ) -> Result<CallToolResult, ErrorData> {
        let resolution = self.corpus.resolve(query, Utc::now().date_naive());
        let result = serde_json::to_value(resolution).map_err(|error| {
            eprintln!("business-policy-lookup: {error}");
            ErrorData::internal_error("Could not encode policy resolution", None)
        })?;
        Ok(CallToolResult::structured(result))
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for PolicyLookup {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [path] = args.as_slice() else {
        return Err(
            "Usage: business-policy-lookup <corpus.json> | agent-policy-lookup <corpus.json>"
                .into(),
        );
    };
    let corpus = Corpus::from_json(&std::fs::read_to_string(path)?)?;
    PolicyLookup {
        corpus: Arc::new(corpus),
        tool_router: PolicyLookup::tool_router(),
    }
    .serve(rmcp::transport::stdio())
    .await?
    .waiting()
    .await?;
    Ok(())
}
