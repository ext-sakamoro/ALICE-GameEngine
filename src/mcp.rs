//! MCP (Model Context Protocol) server for engine remote control.
//!
//! Exposes engine state as JSON-RPC tools that can be called from
//! Claude Code, Cursor, or any MCP-compatible client over stdio.
//!
//! ## Available Tools
//!
//! | Tool | Description |
//! |------|-------------|
//! | `scene_list` | List all nodes in the scene |
//! | `scene_add_node` | Add a node (mesh/sdf/light/camera) |
//! | `scene_remove_node` | Remove a node by ID |
//! | `scene_set_transform` | Set node position/rotation/scale |
//! | `physics_add_body` | Add a rigid body to `EngineContext::physics` (`physics` feature only) |
//! | `physics_step` | Advance the clock by N frames of 1/60 s; with the `physics` feature also the physics world |
//! | `animation_play` | Play an animation clip |
//! | `engine_status` | Get frame count, time, node count |

use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// MCP Request / Response
// ---------------------------------------------------------------------------

/// Protocol version reported by `initialize` when the client does not name one.
///
/// The client's requested version is echoed back when present, so this is only
/// the fallback for a client that omits it.
pub const MCP_PROTOCOL_VERSION: &str = "2024-11-05";

/// JSON-RPC request from an MCP client.
///
/// `id` is absent for notifications (e.g. `notifications/initialized`), and
/// JSON-RPC 2.0 forbids answering those — [`McpHandler::handle`] returns `None`
/// for them.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpRequest {
    pub jsonrpc: String,
    #[serde(default)]
    pub id: Option<u64>,
    pub method: String,
    #[serde(default)]
    pub params: serde_json::Value,
}

/// JSON-RPC response to an MCP client.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpResponse {
    pub jsonrpc: String,
    pub id: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<McpError>,
}

/// JSON-RPC error.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpError {
    pub code: i32,
    pub message: String,
}

impl McpResponse {
    #[must_use]
    pub fn success(id: u64, result: serde_json::Value) -> Self {
        Self {
            jsonrpc: "2.0".to_string(),
            id,
            result: Some(result),
            error: None,
        }
    }

    #[must_use]
    pub fn error(id: u64, code: i32, message: &str) -> Self {
        Self {
            jsonrpc: "2.0".to_string(),
            id,
            result: None,
            error: Some(McpError {
                code,
                message: message.to_string(),
            }),
        }
    }
}

// ---------------------------------------------------------------------------
// Tool definitions
// ---------------------------------------------------------------------------

/// MCP tool definition for `tools/list`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpTool {
    pub name: String,
    pub description: String,
    #[serde(rename = "inputSchema")]
    pub input_schema: serde_json::Value,
}

/// Returns the list of all available engine tools.
#[must_use]
pub fn tool_definitions() -> Vec<McpTool> {
    vec![
        McpTool {
            name: "scene_list".to_string(),
            description: "List all nodes in the scene graph".to_string(),
            input_schema: serde_json::json!({"type": "object", "properties": {}}),
        },
        McpTool {
            name: "scene_add_node".to_string(),
            description: "Add a node to the scene (mesh, sdf, light, camera, empty)".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "name": {"type": "string"},
                    "kind": {"type": "string", "enum": ["mesh", "sdf", "light", "camera", "empty"]},
                    "x": {"type": "number"}, "y": {"type": "number"}, "z": {"type": "number"}
                },
                "required": ["name", "kind"]
            }),
        },
        McpTool {
            name: "scene_remove_node".to_string(),
            description: "Remove a node by ID".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {"id": {"type": "integer"}},
                "required": ["id"]
            }),
        },
        McpTool {
            name: "scene_set_transform".to_string(),
            description: "Set a node's position".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "id": {"type": "integer"},
                    "x": {"type": "number"}, "y": {"type": "number"}, "z": {"type": "number"}
                },
                "required": ["id"]
            }),
        },
        McpTool {
            name: "engine_status".to_string(),
            description: "Get engine status (time, frames, nodes)".to_string(),
            input_schema: serde_json::json!({"type": "object", "properties": {}}),
        },
        McpTool {
            name: "physics_step".to_string(),
            description: "Advance the engine clock by N frames of 1/60 s (and the physics world, when built with it)"
                .to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {"frames": {"type": "integer", "default": 1}},
            }),
        },
        #[cfg(feature = "physics")]
        McpTool {
            name: "physics_add_body".to_string(),
            description: "Add a sphere body to the physics world, returns its id".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "x": {"type": "number"}, "y": {"type": "number"}, "z": {"type": "number"},
                    "mass": {"type": "number", "default": 1.0},
                    "radius": {"type": "number", "default": 0.5},
                    "kind": {"type": "string", "enum": ["dynamic", "static"], "default": "dynamic"}
                }
            }),
        },
        McpTool {
            name: "scene_find_by_name".to_string(),
            description: "Find a node by name, returns its ID".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {"name": {"type": "string"}},
                "required": ["name"]
            }),
        },
        McpTool {
            name: "scene_summary".to_string(),
            description: "Get scene summary (mesh/sdf/light/camera counts)".to_string(),
            input_schema: serde_json::json!({"type": "object", "properties": {}}),
        },
    ]
}

// ---------------------------------------------------------------------------
// McpHandler — processes requests against EngineContext
// ---------------------------------------------------------------------------

/// Handles MCP requests by operating on the engine context.
pub struct McpHandler;

impl McpHandler {
    /// Dispatches a request to the appropriate handler.
    ///
    /// Returns `None` for notifications (= requests without an `id`): JSON-RPC
    /// 2.0 forbids answering those, and a client that gets a response to its
    /// `notifications/initialized` may drop the session.
    #[must_use]
    pub fn handle(
        request: &McpRequest,
        ctx: &mut crate::engine::EngineContext,
    ) -> Option<McpResponse> {
        let id = request.id?;
        Some(match request.method.as_str() {
            // MCP handshake — without this a client never finishes connecting,
            // so the tools below were unreachable in practice
            "initialize" => McpResponse::success(
                id,
                serde_json::json!({
                    "protocolVersion": request
                        .params
                        .get("protocolVersion")
                        .and_then(|v| v.as_str())
                        .unwrap_or(MCP_PROTOCOL_VERSION),
                    "capabilities": { "tools": {} },
                    "serverInfo": {
                        "name": "alice-game-engine",
                        "version": env!("CARGO_PKG_VERSION"),
                    },
                }),
            ),
            "ping" => McpResponse::success(id, serde_json::json!({})),
            "tools/list" => {
                McpResponse::success(id, serde_json::json!({"tools": tool_definitions()}))
            }
            "tools/call" => {
                let tool_name = request
                    .params
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let args = request.params.get("arguments").cloned().unwrap_or_default();
                Self::call_tool(id, tool_name, &args, ctx)
            }
            _ => McpResponse::error(id, -32601, "Method not found"),
        })
    }

    #[allow(clippy::too_many_lines)]
    fn call_tool(
        id: u64,
        name: &str,
        args: &serde_json::Value,
        ctx: &mut crate::engine::EngineContext,
    ) -> McpResponse {
        use crate::scene_graph::{CameraData, LightData, MeshData, Node, NodeKind, SdfData};

        match name {
            "scene_list" => {
                let mut nodes = Vec::new();
                for i in 0..1000_u32 {
                    let nid = crate::scene_graph::NodeId(i);
                    if let Some(node) = ctx.scene.get(nid) {
                        nodes.push(serde_json::json!({
                            "id": i,
                            "name": node.name,
                            "kind": format!("{:?}", node.kind),
                            "visible": node.visible,
                        }));
                    }
                }
                McpResponse::success(id, serde_json::json!({"nodes": nodes}))
            }
            "scene_add_node" => {
                let name_str = args
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("unnamed");
                let kind_str = args.get("kind").and_then(|v| v.as_str()).unwrap_or("empty");
                let x = args
                    .get("x")
                    .and_then(serde_json::Value::as_f64)
                    .unwrap_or(0.0) as f32;
                let y = args
                    .get("y")
                    .and_then(serde_json::Value::as_f64)
                    .unwrap_or(0.0) as f32;
                let z = args
                    .get("z")
                    .and_then(serde_json::Value::as_f64)
                    .unwrap_or(0.0) as f32;

                let kind = match kind_str {
                    "mesh" => NodeKind::Mesh(MeshData::default()),
                    "camera" => NodeKind::Camera(CameraData::default()),
                    "light" => NodeKind::Light(LightData::default()),
                    "sdf" => NodeKind::Sdf(SdfData::default()),
                    _ => NodeKind::Empty,
                };
                let mut node = Node::new(name_str, kind);
                node.local_transform.position = crate::math::Vec3::new(x, y, z);
                let nid = ctx.scene.add(node);
                McpResponse::success(id, serde_json::json!({"id": nid.0}))
            }
            "scene_remove_node" => {
                let node_id = args
                    .get("id")
                    .and_then(serde_json::Value::as_u64)
                    .unwrap_or(0) as u32;
                ctx.scene.remove(crate::scene_graph::NodeId(node_id));
                McpResponse::success(id, serde_json::json!({"removed": node_id}))
            }
            "scene_set_transform" => {
                let node_id = args
                    .get("id")
                    .and_then(serde_json::Value::as_u64)
                    .unwrap_or(0) as u32;
                let x = args
                    .get("x")
                    .and_then(serde_json::Value::as_f64)
                    .unwrap_or(0.0) as f32;
                let y = args
                    .get("y")
                    .and_then(serde_json::Value::as_f64)
                    .unwrap_or(0.0) as f32;
                let z = args
                    .get("z")
                    .and_then(serde_json::Value::as_f64)
                    .unwrap_or(0.0) as f32;
                if let Some(node) = ctx.scene.get_mut(crate::scene_graph::NodeId(node_id)) {
                    node.local_transform.position = crate::math::Vec3::new(x, y, z);
                }
                McpResponse::success(id, serde_json::json!({"ok": true}))
            }
            "engine_status" => McpResponse::success(
                id,
                serde_json::json!({
                    "frame_count": ctx.time.frame_count,
                    "total_seconds": ctx.time.total_seconds,
                    "node_count": ctx.scene.node_count(),
                    "plugin_count": ctx.plugins.count(),
                }),
            ),
            "physics_step" => {
                let frames = args
                    .get("frames")
                    .and_then(serde_json::Value::as_u64)
                    .unwrap_or(1);
                #[allow(unused_mut)]
                let mut fixed_steps = 0_u64;
                for _ in 0..frames {
                    ctx.time.tick(1.0 / 60.0);
                    #[cfg(feature = "physics")]
                    {
                        match ctx.physics.update(1.0 / 60.0) {
                            Ok(n) => fixed_steps += u64::from(n),
                            Err(e) => {
                                return McpResponse::error(id, -32000, &e.to_string());
                            }
                        }
                    }
                }
                McpResponse::success(
                    id,
                    serde_json::json!({"stepped": frames, "fixed_steps": fixed_steps}),
                )
            }
            #[cfg(feature = "physics")]
            "physics_add_body" => {
                let num = |key: &str, default: f64| {
                    args.get(key)
                        .and_then(serde_json::Value::as_f64)
                        .unwrap_or(default) as f32
                };
                let position = glam::Vec3::new(num("x", 0.0), num("y", 0.0), num("z", 0.0));
                let radius = num("radius", 0.5);
                let desc = match args
                    .get("kind")
                    .and_then(|v| v.as_str())
                    .unwrap_or("dynamic")
                {
                    "dynamic" => {
                        crate::physics3d::BodyDesc::dynamic(position, num("mass", 1.0), radius)
                    }
                    "static" => crate::physics3d::BodyDesc::fixed(position, radius),
                    other => {
                        return McpResponse::error(
                            id,
                            -32602,
                            &format!("Unknown body kind: {other}"),
                        );
                    }
                };
                let body = ctx.physics.add_body(desc);
                McpResponse::success(id, serde_json::json!({"body": body.to_bits()}))
            }
            "scene_find_by_name" => {
                let name_str = args.get("name").and_then(|v| v.as_str()).unwrap_or("");
                let result = ctx.scene.find_by_name(name_str).map_or_else(
                    || serde_json::json!({"id": null}),
                    |nid| serde_json::json!({"id": nid.0}),
                );
                McpResponse::success(id, result)
            }
            "scene_summary" => McpResponse::success(
                id,
                serde_json::json!({
                    "nodes": ctx.scene.node_count(),
                    "meshes": ctx.scene.meshes().len(),
                    "sdfs": ctx.scene.sdf_volumes().len(),
                    "lights": ctx.scene.lights().len(),
                    "cameras": ctx.scene.cameras().len(),
                }),
            ),
            _ => McpResponse::error(id, -32602, &format!("Unknown tool: {name}")),
        }
    }
}

// ---------------------------------------------------------------------------
// Stdio transport (line-delimited JSON)
// ---------------------------------------------------------------------------

/// Parses a JSON-RPC request from a string.
///
/// # Errors
///
/// Returns `serde_json::Error` if parsing fails.
pub fn parse_request(json: &str) -> Result<McpRequest, serde_json::Error> {
    serde_json::from_str(json)
}

/// Serializes a response to a JSON string.
///
/// # Errors
///
/// Returns `serde_json::Error` if serialization fails.
pub fn serialize_response(response: &McpResponse) -> Result<String, serde_json::Error> {
    serde_json::to_string(response)
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::EngineContext;

    #[test]
    fn tool_definitions_count() {
        let tools = tool_definitions();
        assert!(tools.len() >= 6);
    }

    #[test]
    fn handle_tools_list() {
        let mut ctx = EngineContext::new();
        let req = McpRequest {
            jsonrpc: "2.0".to_string(),
            id: Some(1),
            method: "tools/list".to_string(),
            params: serde_json::Value::Null,
        };
        let resp =
            McpHandler::handle(&req, &mut ctx).expect("request with an id must produce a response");
        assert!(resp.result.is_some());
        assert!(resp.error.is_none());
    }

    #[test]
    fn handle_scene_add_node() {
        let mut ctx = EngineContext::new();
        let req = McpRequest {
            jsonrpc: "2.0".to_string(),
            id: Some(2),
            method: "tools/call".to_string(),
            params: serde_json::json!({
                "name": "scene_add_node",
                "arguments": {"name": "cube1", "kind": "mesh", "x": 1.0, "y": 2.0, "z": 3.0}
            }),
        };
        let resp =
            McpHandler::handle(&req, &mut ctx).expect("request with an id must produce a response");
        assert!(resp.result.is_some());
        assert_eq!(ctx.scene.node_count(), 1);
    }

    #[test]
    fn handle_scene_list() {
        let mut ctx = EngineContext::new();
        ctx.scene.add(crate::scene_graph::Node::new(
            "test",
            crate::scene_graph::NodeKind::Empty,
        ));
        let req = McpRequest {
            jsonrpc: "2.0".to_string(),
            id: Some(3),
            method: "tools/call".to_string(),
            params: serde_json::json!({"name": "scene_list", "arguments": {}}),
        };
        let resp =
            McpHandler::handle(&req, &mut ctx).expect("request with an id must produce a response");
        let nodes = resp.result.unwrap()["nodes"].as_array().unwrap().len();
        assert_eq!(nodes, 1);
    }

    #[test]
    fn handle_engine_status() {
        let mut ctx = EngineContext::new();
        ctx.time.tick(0.5);
        let req = McpRequest {
            jsonrpc: "2.0".to_string(),
            id: Some(4),
            method: "tools/call".to_string(),
            params: serde_json::json!({"name": "engine_status", "arguments": {}}),
        };
        let resp =
            McpHandler::handle(&req, &mut ctx).expect("request with an id must produce a response");
        let result = resp.result.unwrap();
        assert_eq!(result["frame_count"], 1);
    }

    #[test]
    fn handle_scene_remove() {
        let mut ctx = EngineContext::new();
        ctx.scene.add(crate::scene_graph::Node::new(
            "temp",
            crate::scene_graph::NodeKind::Empty,
        ));
        let req = McpRequest {
            jsonrpc: "2.0".to_string(),
            id: Some(5),
            method: "tools/call".to_string(),
            params: serde_json::json!({"name": "scene_remove_node", "arguments": {"id": 0}}),
        };
        let _ = McpHandler::handle(&req, &mut ctx);
        assert_eq!(ctx.scene.node_count(), 0);
    }

    #[test]
    fn handle_set_transform() {
        let mut ctx = EngineContext::new();
        ctx.scene.add(crate::scene_graph::Node::new(
            "obj",
            crate::scene_graph::NodeKind::Empty,
        ));
        let req = McpRequest {
            jsonrpc: "2.0".to_string(),
            id: Some(6),
            method: "tools/call".to_string(),
            params: serde_json::json!({"name": "scene_set_transform", "arguments": {"id": 0, "x": 10.0, "y": 20.0, "z": 30.0}}),
        };
        let _ = McpHandler::handle(&req, &mut ctx);
        let pos = ctx
            .scene
            .get(crate::scene_graph::NodeId(0))
            .unwrap()
            .local_transform
            .position;
        assert!((pos.x() - 10.0).abs() < 1e-6);
    }

    #[test]
    fn handle_unknown_method() {
        let mut ctx = EngineContext::new();
        let req = McpRequest {
            jsonrpc: "2.0".to_string(),
            id: Some(7),
            method: "unknown".to_string(),
            params: serde_json::Value::Null,
        };
        let resp =
            McpHandler::handle(&req, &mut ctx).expect("request with an id must produce a response");
        assert!(resp.error.is_some());
    }

    #[test]
    fn handle_unknown_tool() {
        let mut ctx = EngineContext::new();
        let req = McpRequest {
            jsonrpc: "2.0".to_string(),
            id: Some(8),
            method: "tools/call".to_string(),
            params: serde_json::json!({"name": "nonexistent", "arguments": {}}),
        };
        let resp =
            McpHandler::handle(&req, &mut ctx).expect("request with an id must produce a response");
        assert!(resp.error.is_some());
    }

    #[test]
    fn parse_and_serialize() {
        let json = r#"{"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}"#;
        let req = parse_request(json).unwrap();
        assert_eq!(req.method, "tools/list");
        let resp = McpResponse::success(1, serde_json::json!({"ok": true}));
        let s = serialize_response(&resp).unwrap();
        assert!(s.contains("ok"));
    }

    #[test]
    fn physics_step_tool() {
        let mut ctx = EngineContext::new();
        let req = McpRequest {
            jsonrpc: "2.0".to_string(),
            id: Some(9),
            method: "tools/call".to_string(),
            params: serde_json::json!({"name": "physics_step", "arguments": {"frames": 10}}),
        };
        let _ = McpHandler::handle(&req, &mut ctx);
        assert_eq!(ctx.time.frame_count, 10);
    }

    #[cfg(feature = "physics")]
    #[test]
    fn physics_add_body_and_step_move_the_body() {
        let mut ctx = EngineContext::new();
        let call = |ctx: &mut EngineContext, name: &str, args: serde_json::Value| {
            let req = McpRequest {
                jsonrpc: "2.0".to_string(),
                id: Some(1),
                method: "tools/call".to_string(),
                params: serde_json::json!({"name": name, "arguments": args}),
            };
            McpHandler::handle(&req, ctx).expect("request with an id must produce a response")
        };
        assert!(tool_definitions()
            .iter()
            .any(|t| t.name == "physics_add_body"));
        let resp = call(
            &mut ctx,
            "physics_add_body",
            serde_json::json!({"y": 10.0, "mass": 2.0}),
        );
        let bits = resp.result.unwrap()["body"].as_u64().unwrap();
        let body = crate::physics3d::BodyHandle::from_bits(bits);
        assert_eq!(
            ctx.physics.position(body),
            Some(glam::Vec3::new(0.0, 10.0, 0.0))
        );
        let resp = call(&mut ctx, "physics_step", serde_json::json!({"frames": 60}));
        assert_eq!(resp.result.unwrap()["fixed_steps"], 60);
        // 1 s of free fall: v = -g
        let v = ctx.physics.velocity(body).unwrap();
        assert!((v.y + 9.81).abs() < 1e-3, "vy {}", v.y);
        let bad = call(
            &mut ctx,
            "physics_add_body",
            serde_json::json!({"kind": "ghost"}),
        );
        assert!(bad.error.is_some());
    }

    // -----------------------------------------------------------------------
    // handshake — without `initialize` a client never reaches the tools above
    // -----------------------------------------------------------------------

    #[test]
    fn initialize_echoes_the_requested_protocol_version_and_names_the_server() {
        let mut ctx = EngineContext::new();
        let req = McpRequest {
            jsonrpc: "2.0".to_string(),
            id: Some(1),
            method: "initialize".to_string(),
            params: serde_json::json!({
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": {"name": "probe", "version": "0.0.0"},
            }),
        };
        let resp = McpHandler::handle(&req, &mut ctx).expect("initialize must be answered");
        let result = resp.result.expect("initialize returns a result");
        assert_eq!(result["protocolVersion"], "2025-06-18");
        assert_eq!(result["serverInfo"]["name"], "alice-game-engine");
        assert_eq!(result["serverInfo"]["version"], env!("CARGO_PKG_VERSION"));
        assert!(
            result["capabilities"].get("tools").is_some(),
            "tools capability must be advertised since tools/list is implemented"
        );
    }

    #[test]
    fn initialize_without_a_requested_version_falls_back_to_the_constant() {
        let mut ctx = EngineContext::new();
        let req = McpRequest {
            jsonrpc: "2.0".to_string(),
            id: Some(7),
            method: "initialize".to_string(),
            params: serde_json::json!({}),
        };
        let resp = McpHandler::handle(&req, &mut ctx).expect("initialize must be answered");
        let result = resp.result.expect("initialize returns a result");
        assert_eq!(result["protocolVersion"], MCP_PROTOCOL_VERSION);
    }

    #[test]
    fn a_notification_is_not_answered() {
        // JSON-RPC 2.0: id の無い要求に response を返してはいけない
        // `notifications/initialized` に応答すると client が session を切る
        let mut ctx = EngineContext::new();
        let req = McpRequest {
            jsonrpc: "2.0".to_string(),
            id: None,
            method: "notifications/initialized".to_string(),
            params: serde_json::json!({}),
        };
        assert!(McpHandler::handle(&req, &mut ctx).is_none());
    }

    #[test]
    fn a_notification_parses_even_though_it_has_no_id() {
        // stdio loop は parse 段で落とさずに handle まで渡す必要がある
        let req = parse_request(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#)
            .expect("a notification must parse");
        assert!(req.id.is_none());
        assert_eq!(req.method, "notifications/initialized");
    }

    #[test]
    fn ping_is_answered_with_an_empty_result() {
        let mut ctx = EngineContext::new();
        let req = McpRequest {
            jsonrpc: "2.0".to_string(),
            id: Some(3),
            method: "ping".to_string(),
            params: serde_json::json!({}),
        };
        let resp = McpHandler::handle(&req, &mut ctx).expect("ping must be answered");
        assert_eq!(resp.result, Some(serde_json::json!({})));
        assert!(resp.error.is_none());
    }

    /// A `physics_step` whose world step leaves the `Fix128` range answers
    /// with error -32000 and no result. Scene: no gravity, one body moving at
    /// 8e18 m/s, a fixed step h = 2 s with 1 substep, so `physics_step` runs
    /// one world step per 120 frames. The XPBD prediction's product v·h =
    /// 1.6e19 m is past the integer range of `Fix128` (|x| < 2⁶³ ≈ 9.22e18),
    /// so the first world step raises the flag; 240 frames ask for two.
    #[cfg(feature = "physics")]
    #[test]
    fn physics_step_reports_an_out_of_range_world() {
        use crate::physics3d::{BodyDesc, Broadphase, PhysicsConfig, PhysicsWorld};
        let mut ctx = EngineContext::new();
        ctx.physics = PhysicsWorld::new(PhysicsConfig {
            gravity: glam::Vec3::ZERO,
            fixed_dt: 2.0,
            max_steps_per_update: 4,
            substeps: 1,
            broadphase: Broadphase::DynamicTree,
        });
        let mut body = BodyDesc::dynamic(glam::Vec3::ZERO, 1.0, 1.0);
        body.velocity = glam::Vec3::new(8.0e18, 0.0, 0.0);
        ctx.physics.add_body(body);
        let req = McpRequest {
            jsonrpc: "2.0".to_string(),
            id: Some(7),
            method: "tools/call".to_string(),
            params: serde_json::json!({"name": "physics_step", "arguments": {"frames": 240}}),
        };
        let resp = McpHandler::handle(&req, &mut ctx).expect("a call with an id is answered");
        assert!(
            resp.result.is_none(),
            "no success for a failed step: {resp:?}"
        );
        let err = resp.error.expect("an error response");
        assert_eq!(err.code, -32000);
        assert!(err.message.contains("fixed-point range"), "{}", err.message);
    }
}
