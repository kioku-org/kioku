use crate::auth::bearer_token_from_context;
use crate::clients::hivemind::HivemindClient;
use crate::clients::kioku::KiokuClient;
use crate::config::Config;
use crate::error::error_result;
use crate::tools;
use rmcp::model::{
    CallToolRequestParams, CallToolResult, GetPromptRequestParams, GetPromptResult,
    ListPromptsResult, ListToolsResult, PaginatedRequestParams, ServerInfo,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler};
use std::sync::Arc;

#[derive(Clone)]
pub struct KiokuMcpService {
    pub http: reqwest::Client,
    pub config: Arc<Config>,
    pub hivemind: HivemindClient,
    pub kioku: KiokuClient,
}

impl ServerHandler for KiokuMcpService {
    fn get_info(&self) -> ServerInfo {
        ServerInfo::default()
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult {
            tools: tools::all_tools(),
            meta: None,
            next_cursor: None,
        })
    }

    async fn list_prompts(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListPromptsResult, ErrorData> {
        Ok(ListPromptsResult {
            prompts: tools::prompts::all_prompts(),
            next_cursor: None,
            meta: None,
        })
    }

    async fn get_prompt(
        &self,
        request: GetPromptRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<GetPromptResult, ErrorData> {
        tools::prompts::dispatch(request)
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let name = request.name.clone();
        let args = request.arguments.as_ref();
        let Some(token) = bearer_token_from_context(&context) else {
            return Ok(error_result(
                "Missing credentials (send Authorization: Bearer <token>).",
            ));
        };
        tools::dispatch(self, &name, args, &token).await
    }
}
