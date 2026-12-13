---
author: Ray
title: Embed a guarded object effect in MCP
description: How a trusted host links the guarded MCP server without enabling unbound execution.
audience: [maintainer]
status: current
authority: canonical
verificationGate: docs_acceptance
---

# Embed a guarded object effect in MCP

This is a host integration API, not a tool in the stock `ai-cockpit mcp` server. A host can embed the guarded server in a private, authenticated task session and expose one fixed object effect. A repository may declare project rules and operation capabilities, but it cannot register the provider, authenticate the caller, or turn a rule declaration into permission. The object repository does not have to use Rust; the trusted embedding host links the Rust libraries.

An Agent can translate the user’s words into a typed operation proposal using the host’s display label. That label is for discovery only: the trusted host still resolves the actual effect and binding, and a proposal supplies no authority.

1. The host selects the repository and authenticates the task session. From trusted sources, it binds the current caller, Work Item, approved scope, effect, operation, object, and any required destination. It keeps one semantic attempt identity for the same approved invocation, including reconnects.
2. In host-owned code, compose `RegisteredObjectEffect` with one fixed provider, an authority reader and a durable journal. The provider must check the exact current rules and authority at its commit boundary, and independently observe the operation's exact receipt. The session passes the resulting `HostedObjectTool` to `serve_with_hosted_object_tool`. The [compiled MCP fixture](../../crates/cockpit-mcp/tests/hosted_object_tool.rs) illustrates this wiring using an inert local effect and a test-only journal; it is not a deployment provider. The tool is only listed and dispatched while the served checkout, observed repository identity and Runtime still match the host binding.
3. Only that hosted connection lists `invoke_hosted_object_effect`. Its arguments are empty. The tool cannot select an object or destination, create an approval, or return a permit for execution elsewhere. A recorded result includes the observed evidence digest. An unconfirmed result is not success; do not retry the effect or supply a new attempt identity to force it.

This integration protects the registered effect in the host-controlled path. It does not enforce calls made outside that path or add execution ability to a host that cannot enforce the operation and independently verify its result.
