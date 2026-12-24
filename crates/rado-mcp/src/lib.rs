//! An MCP server with which AI agents build, run and debug bots (section 7 of the spec).

mod folder;
mod tools;

use std::path::Path;

use rmcp::model::{
    CallToolRequestParams, CallToolResponse, Implementation, ListToolsResult,
    PaginatedRequestParams, ServerCapabilities, ServerConfig,
};
use rmcp::service::{RequestContext, ServiceExt};
use rmcp::{ErrorData, RoleServer, ServerHandler};

use folder::Folder;

/// What an agent is told of the server as a whole.
const INSTRUCTIONS: &str = "\
rado scrapes web pages with bots. A bot is a JSON file with steps that run in Chrome and output rows. \
`steps` documents the format; read it before you write a bot. `check` finds mistakes in one, and writes it to a file.";

/// Serves on standard input and output until the client goes away. Agents can use the bots in
/// `folder`.
pub async fn serve(folder: &Path) -> Result<(), String> {
    let server = Server {
        folder: Folder::new(folder)?,
    };
    let running = server.serve(rmcp::transport::stdio()).await;
    let running = running.map_err(|e| format!("cannot serve: {e}"))?;
    let ended = running.waiting().await;
    ended.map(drop).map_err(|e| format!("cannot serve: {e}"))
}

struct Server {
    folder: Folder,
}

impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        let mut info = ServerConfig::new(ServerCapabilities::builder().enable_tools().build());
        info.server_info = Implementation::new("rado", env!("CARGO_PKG_VERSION"));
        info.instructions = Some(INSTRUCTIONS.into());
        info
    }

    async fn list_tools(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult::with_all_items(tools::list()))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let arguments = request.arguments.unwrap_or_default();
        let result = self.call(&request.name, arguments.into());
        Ok(result?.into())
    }
}
