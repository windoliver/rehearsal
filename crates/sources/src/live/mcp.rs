use super::*;

// A server's description or annotation cannot add to this list. Only the
// exact tool selected by the user is eligible. Content never becomes arguments.
pub(super) fn allowed(name: &str) -> bool {
    matches!(
        name,
        "list_issues"
            | "list_notes"
            | "list_tasks"
            | "list_projects"
            | "list_pages"
            | "list_documents"
    )
}
impl Reader<'_> {
    pub(super) fn mcp(&self, from: &Cursor) -> Result<Batch, String> {
        let mut session = None;
        let mut call = |id: Option<u64>, method: &str, params: Json| -> Result<Json, String> {
            let mut body = json!({"jsonrpc":"2.0","method":method,"params":params});
            if let Some(n) = id {
                body["id"] = json!(n);
            }
            let r = self.http.send(Request {
                url: self.config.address.clone(),
                token: self.config.token.clone(),
                session: session.clone(),
                rpc: Some(body),
                ..Default::default()
            })?;
            r.check()?;
            if id == Some(1) {
                session = r.session.clone();
            }
            let Some(n) = id else { return Ok(Json::Null) };
            let reply = if r.content_type.starts_with("text/event-stream") {
                String::from_utf8_lossy(&r.bytes)
                    .lines()
                    .filter_map(|line| {
                        serde_json::from_str::<Json>(line.strip_prefix("data:")?.trim()).ok()
                    })
                    .find(|v| v["id"] == n)
                    .ok_or("Missing MCP response.")?
            } else {
                r.json()?
            };
            if reply["id"] != n
                || !reply["result"].is_object()
                || reply["result"]["isError"] == true
            {
                return Err("MCP read failed. Check permission for the selected tool.".into());
            }
            Ok(reply["result"].clone())
        };
        call(
            Some(1),
            "initialize",
            json!({"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"rehearsal","version":env!("CARGO_PKG_VERSION")}}),
        )?;
        call(None, "notifications/initialized", json!({}))?;
        let listed = call(Some(2), "tools/list", json!({}))?;
        let name = &self.config.tool;
        if !allowed(name)
            || !rows(&listed, "tools")?.iter().any(|t| {
                t["name"] == *name
                    && t["annotations"]["readOnlyHint"] == true
                    && t["annotations"]["destructiveHint"] != true
            })
        {
            return Err("The chosen tool is unavailable or not marked read-only.".into());
        }
        let result = call(Some(3), "tools/call", json!({"name":name,"arguments":{}}))?;
        let text = rows(&result, "content")?
            .iter()
            .filter(|c| c["type"] == "text")
            .filter_map(|c| c["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n");
        let text = if text.is_empty() && result["structuredContent"].is_object() {
            result["structuredContent"].to_string()
        } else {
            text
        };
        let e = self.document(from, name, text.as_bytes(), "text/plain")?;
        Ok((vec![e], self.now.to_string()))
    }
}
