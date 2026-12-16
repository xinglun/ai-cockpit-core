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

An Agent can translate the user’s words into a typed operation proposal using the host’s display label. The label only helps the Agent find the tool. The adapter reports the actual operation, object and destination; it does not decide whether the Agent may act. AI Cockpit checks whether this Agent may use this tool for this exact operation in the current Work Item. It does not grant permission to the tool itself.

A managed call uses the project rule snapshot from the last successful sync of the configured remote branch. AI Cockpit uses that Git revision as the baseline and compares the SHA-256 of the exact local rule file bytes with the synced copy; a local edit, staged change or local-only commit does not activate a rule. Execution does not contact the remote for each call.

When composing Scope planning with a synchronized policy session, start a new protected Work Item directly. Activating an existing protected draft without exact recovery evidence is refused before it changes the Contract or Summary. Ordinary draft activation is unchanged.

1. The host selects the repository and authenticates the task session. From trusted sources, it binds the current caller, Work Item, approved scope, effect, operation, object, and any required destination. It keeps one semantic attempt identity for the same approved invocation, including reconnects.
2. In host-owned code, compose `RegisteredObjectEffect` with one fixed provider, an authority reader and a durable journal. At the point where the operation takes effect, the provider must enforce AI Cockpit’s decision for that exact operation and independently observe its receipt. The session passes the resulting `HostedObjectTool` to `serve_with_hosted_object_tool`. The [compiled MCP fixture](../../crates/cockpit-mcp/tests/hosted_object_tool.rs) illustrates this wiring using an inert local effect and a test-only journal; it is not a deployment provider. The tool is only listed and dispatched while the served checkout, observed repository identity and Runtime still match the host binding.

   Before exposing the hosted tool, initialize `ConfiguredObjectPolicySession::synchronize` for the exact attached checkout and repository, and bind the executor with `.with_synced_policy(&session)`. When the synced snapshot contains rules, register the exact operation binding and selector with `.with_policy_selector(binding, selector)`; do not derive either from request arguments. Verified absence of project rules is different from an unavailable policy. The host calls `session.refresh()` when it needs to adopt a newer synchronized policy; rule submission is a separate operation.
3. Only that hosted connection lists `invoke_hosted_object_effect`. Its arguments are empty. The tool cannot select an object or destination, create an approval, or return a permit for execution elsewhere. A recorded result includes the observed evidence digest. An unconfirmed result is not success; do not retry the effect or supply a new attempt identity to force it.

This integration governs the Agent’s registered execution path, not a person’s manual actions. For example, AI Cockpit checks whether an Agent may send an email through a registered tool; it does not govern a person sending mail in their email client. Agent paths outside this integration are not covered. If an adapter cannot enforce the decision or verify the result, it must not offer that operation as protected.
