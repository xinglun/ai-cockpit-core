use clap::{ArgAction, Args, Command, ValueEnum};
pub use cockpit_protocol::{
    WORK_ITEM_USAGE_RECORD_REQUEST_DESCRIPTION, normalize_work_item_outcome_language,
};
use serde::{Deserialize, Serialize};

pub const INTERFACE_DESCRIPTION_SCHEMA_VERSION: u32 = 1;
pub const WORK_ITEM_OUTCOME_SURFACE: &str = "work-item-outcome";
pub const WORK_ITEM_USAGE_RECORD_SURFACE: &str = "work-item-usage-record";
pub const WORK_ITEM_USAGE_IMPORT_SURFACE: &str = "work-item-usage-import";
pub const WORK_ITEM_USAGE_IMPORT_INPUT_DESCRIPTION: &str = "Strict UsageImportRequest JSON file; parses explicitly supplied response counters, not authenticated metering.";
pub const WORK_ITEM_USAGE_IMPORT_REQUEST_DESCRIPTION: &str = "Strict UsageImportRequest object; supplied response bytes remain caller claims, missing counts remain unknown.";
pub const WORK_ITEM_MATERIAL_REVIEW_PLAN_SURFACE: &str = "work-item-material-review-plan";
pub const WORK_ITEM_MATERIAL_REVIEW_RECORD_SURFACE: &str = "work-item-material-review-record";
pub const WORK_ITEM_MATERIAL_CANDIDATE_FREEZE_SURFACE: &str = "work-item-material-review-freeze";
pub const WORK_ITEM_MATERIAL_CANDIDATE_FREEZE_TOOL: &str = "work_item_material_candidate_freeze";
pub const WORK_ITEM_MATERIAL_CANDIDATE_PRESERVE_TOOL: &str =
    "work_item_material_candidate_preserve";
pub const WORK_ITEM_MATERIAL_CANDIDATE_PRESERVE_SURFACE: &str =
    "work-item-material-review-preserve";
pub const MATERIAL_CANDIDATE_PRESERVE_DESCRIPTION: &str = "Preserve an exact legacy source candidate locally without approving review or changing its work item.";
pub const MATERIAL_CANDIDATE_FREEZE_DESCRIPTION: &str = "Plan an exact staged local candidate or explicitly apply its bound plan without staging, publishing, or changing material review.";
pub const MATERIAL_CANDIDATE_MESSAGE_DESCRIPTION: &str = "Read-only preparation with an explicit Git commit message. Mutually exclusive with applying a plan.";
pub const MATERIAL_CANDIDATE_APPLY_DESCRIPTION: &str = "Apply the exact previously prepared plan only to its authorized local branch. Mutually exclusive with preparation.";

pub const PORTABLE_EVIDENCE_PLAN_SURFACE: &str = "evidence-bundle-plan";
pub const AUDIT_QUERY_SURFACE: &str = "audit-query";
pub const AUDIT_EXPORT_SURFACE: &str = "audit-export";
pub const WORK_ITEM_USAGE_RECORD_INPUT_DESCRIPTION: &str =
    "Strict UsageRecordRequest JSON file; the Runtime admits and records one caller claim.";
pub const WORK_ITEM_OUTCOME_VIEW_SUMMARY: &str = "summary";
pub const WORK_ITEM_OUTCOME_VIEW_FULL: &str = "full";
pub const WORK_ITEM_OUTCOME_DEFAULT_VIEW: &str = WORK_ITEM_OUTCOME_VIEW_SUMMARY;
pub const WORK_ITEM_OUTCOME_DEFAULT_DELIVERY: bool = false;
pub const WORK_ITEM_OUTCOME_DEFAULT_JSON: bool = false;
pub const WORK_ITEM_OUTCOME_ID_DESCRIPTION: &str = "Canonical Work Item identifier.";
pub const WORK_ITEM_OUTCOME_DELIVERY_DESCRIPTION: &str =
    "Request the immutable full archive delivery payload.";
pub const WORK_ITEM_OUTCOME_JSON_DESCRIPTION: &str =
    "Emit machine-readable JSON instead of the human handoff.";
pub const WORK_ITEM_OUTCOME_VIEW_DESCRIPTION: &str =
    "Select the reader-first summary or complete human view.";
pub const WORK_ITEM_OUTCOME_LANGUAGE_DESCRIPTION: &str = "Active conversation language for the human Outcome; adapters should pass it explicitly, with locale fallback only when omitted.";
pub const WORK_ITEM_OUTCOME_DISPLAY_TIMEZONE_DESCRIPTION: &str =
    "Optional IANA timezone for the human lifecycle display; persisted UTC facts remain unchanged.";
pub const WORK_ITEM_OUTCOME_CANONICAL_WORK_ITEM_ID: &str = "workItemId";
pub const WORK_ITEM_OUTCOME_CANONICAL_DELIVERY: &str = "delivery";
pub const WORK_ITEM_OUTCOME_CANONICAL_JSON: &str = "json";
pub const WORK_ITEM_OUTCOME_CANONICAL_VIEW: &str = "view";
pub const WORK_ITEM_OUTCOME_CANONICAL_LANGUAGE: &str = "language";
pub const WORK_ITEM_OUTCOME_CANONICAL_DISPLAY_TIMEZONE: &str = "displayTimezone";
pub const WORK_ITEM_OUTCOME_CANONICAL_DELIVERY_PROGRESS: &str = "deliveryProgress";
pub const WORK_ITEM_OUTCOME_CLI_WORK_ITEM_ID: &str = "id";
pub const WORK_ITEM_OUTCOME_CLI_DELIVERY: &str = WORK_ITEM_OUTCOME_CANONICAL_DELIVERY;
pub const WORK_ITEM_OUTCOME_CLI_JSON: &str = WORK_ITEM_OUTCOME_CANONICAL_JSON;
pub const WORK_ITEM_OUTCOME_CLI_VIEW: &str = WORK_ITEM_OUTCOME_CANONICAL_VIEW;
pub const WORK_ITEM_OUTCOME_CLI_LANGUAGE: &str = WORK_ITEM_OUTCOME_CANONICAL_LANGUAGE;
pub const WORK_ITEM_OUTCOME_CLI_DISPLAY_TIMEZONE: &str = "display-timezone";
pub const WORK_ITEM_OUTCOME_MCP_WORK_ITEM_ID: &str = WORK_ITEM_OUTCOME_CANONICAL_WORK_ITEM_ID;
pub const WORK_ITEM_OUTCOME_MCP_DELIVERY: &str = WORK_ITEM_OUTCOME_CANONICAL_DELIVERY;
pub const WORK_ITEM_OUTCOME_MCP_VIEW: &str = WORK_ITEM_OUTCOME_CANONICAL_VIEW;
pub const WORK_ITEM_OUTCOME_MCP_LANGUAGE: &str = WORK_ITEM_OUTCOME_CANONICAL_LANGUAGE;
pub const WORK_ITEM_OUTCOME_MCP_DISPLAY_TIMEZONE: &str =
    WORK_ITEM_OUTCOME_CANONICAL_DISPLAY_TIMEZONE;
pub const WORK_ITEM_OUTCOME_MCP_DELIVERY_PROGRESS: &str =
    WORK_ITEM_OUTCOME_CANONICAL_DELIVERY_PROGRESS;
macro_rules! outcome_value_enum {
    ($enum_name:ident, $values_name:ident, $( $variant:ident => $value:expr ),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
        pub enum $enum_name {
            $(
                #[value(name = $value)]
                $variant,
            )+
        }

        impl $enum_name {
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $value,)+
                }
            }
        }

        pub const $values_name: &[&str] = &[$($value),+];
    };
}

outcome_value_enum!(
    WorkItemOutcomeView,
    WORK_ITEM_OUTCOME_VIEW_VALUES,
    Summary => WORK_ITEM_OUTCOME_VIEW_SUMMARY,
    Full => WORK_ITEM_OUTCOME_VIEW_FULL,
);

outcome_value_enum!(
    WorkItemOutcomeLanguage,
    WORK_ITEM_OUTCOME_LANGUAGE_VALUES,
    En => "en",
    Zh => "zh",
    ZhCn => "zh-CN",
    Ja => "ja",
);

#[derive(Clone, Debug, Args)]
pub struct WorkItemOutcomeQueryArgs {
    #[arg(long, help = WORK_ITEM_OUTCOME_ID_DESCRIPTION)]
    pub id: String,
    #[arg(
        long,
        action = ArgAction::SetTrue,
        default_value_t = WORK_ITEM_OUTCOME_DEFAULT_DELIVERY,
        help = WORK_ITEM_OUTCOME_DELIVERY_DESCRIPTION
    )]
    pub delivery: bool,
    #[arg(
        long,
        action = ArgAction::SetTrue,
        default_value_t = WORK_ITEM_OUTCOME_DEFAULT_JSON,
        help = WORK_ITEM_OUTCOME_JSON_DESCRIPTION
    )]
    pub json: bool,
    #[arg(
        long,
        value_enum,
        default_value = WORK_ITEM_OUTCOME_DEFAULT_VIEW,
        help = WORK_ITEM_OUTCOME_VIEW_DESCRIPTION
    )]
    pub view: WorkItemOutcomeView,
    #[arg(long, value_enum, help = WORK_ITEM_OUTCOME_LANGUAGE_DESCRIPTION)]
    pub language: Option<WorkItemOutcomeLanguage>,
    #[arg(long, help = WORK_ITEM_OUTCOME_DISPLAY_TIMEZONE_DESCRIPTION)]
    pub display_timezone: Option<String>,
}

pub fn work_item_outcome_query_command() -> Command {
    WorkItemOutcomeQueryArgs::augment_args(Command::new("outcome"))
}

pub fn work_item_outcome_language_is_valid(value: &str) -> bool {
    WORK_ITEM_OUTCOME_LANGUAGE_VALUES.contains(&value)
}

pub const CAPABILITY_SHOW_SURFACE: &str = WORK_ITEM_OUTCOME_SURFACE;
pub const CAPABILITY_SHOW_SURFACE_VALUES: &[&str] = &[
    WORK_ITEM_OUTCOME_SURFACE,
    WORK_ITEM_USAGE_RECORD_SURFACE,
    WORK_ITEM_USAGE_IMPORT_SURFACE,
    WORK_ITEM_MATERIAL_REVIEW_PLAN_SURFACE,
    WORK_ITEM_MATERIAL_REVIEW_RECORD_SURFACE,
    WORK_ITEM_MATERIAL_CANDIDATE_FREEZE_SURFACE,
    WORK_ITEM_MATERIAL_CANDIDATE_PRESERVE_SURFACE,
    PORTABLE_EVIDENCE_PLAN_SURFACE,
    AUDIT_QUERY_SURFACE,
    AUDIT_EXPORT_SURFACE,
];
pub const CAPABILITY_SHOW_FORMAT_JSON: &str = "json";
pub const CAPABILITY_SHOW_FORMAT_MARKDOWN: &str = "markdown";
pub const CAPABILITY_SHOW_FORMAT_VALUES: &[&str] =
    &[CAPABILITY_SHOW_FORMAT_JSON, CAPABILITY_SHOW_FORMAT_MARKDOWN];
pub const CAPABILITY_SHOW_DEFAULT_FORMAT: &str = CAPABILITY_SHOW_FORMAT_JSON;
pub const CAPABILITY_SHOW_DEFAULT_LANGUAGE: &str = "en";
pub const CAPABILITY_SHOW_LANGUAGE_VALUES: &[&str] = WORK_ITEM_OUTCOME_LANGUAGE_VALUES;
pub const CAPABILITY_SHOW_SURFACE_DESCRIPTION: &str =
    "Optional read-only interface description surface.";
pub const CAPABILITY_SHOW_FORMAT_DESCRIPTION: &str =
    "Description encoding; JSON is language-neutral.";
pub const CAPABILITY_SHOW_LANGUAGE_DESCRIPTION: &str =
    "Markdown labels only; structured facts remain unchanged.";

pub fn work_item_outcome_view_is_valid(value: &str) -> bool {
    WORK_ITEM_OUTCOME_VIEW_VALUES.contains(&value)
}

pub fn capability_show_format_is_valid(value: &str) -> bool {
    CAPABILITY_SHOW_FORMAT_VALUES.contains(&value)
}

pub fn capability_show_language_is_valid(value: &str) -> bool {
    CAPABILITY_SHOW_LANGUAGE_VALUES.contains(&value)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InterfaceDescription {
    pub schema_version: u32,
    pub name: String,
    pub runtime_version: String,
    pub surfaces: Vec<InterfaceSurface>,
}

impl InterfaceDescription {
    pub fn mcp_tool_name(&self) -> Option<std::borrow::Cow<'_, str>> {
        use std::borrow::Cow;

        self.surfaces
            .iter()
            .any(|surface| surface.name == "mcp")
            .then(|| match self.name.as_str() {
                WORK_ITEM_MATERIAL_CANDIDATE_FREEZE_SURFACE => {
                    Cow::Borrowed(WORK_ITEM_MATERIAL_CANDIDATE_FREEZE_TOOL)
                }
                WORK_ITEM_MATERIAL_CANDIDATE_PRESERVE_SURFACE => {
                    Cow::Borrowed(WORK_ITEM_MATERIAL_CANDIDATE_PRESERVE_TOOL)
                }
                name => Cow::Owned(name.replace('-', "_")),
            })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InterfaceSurface {
    pub name: String,
    pub transport: String,
    pub parameters: Vec<InterfaceParameter>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InterfaceParameter {
    pub name: String,
    pub wire_type: String,
    pub required: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
    pub enum_values: Vec<String>,
    pub aliases: Vec<String>,
    pub description: String,
}

fn cli_parameter_from_query_argument(argument: &clap::Arg) -> InterfaceParameter {
    let name = argument
        .get_long()
        .unwrap_or_else(|| argument.get_id().as_str());
    let boolean = matches!(
        argument.get_action(),
        ArgAction::SetTrue | ArgAction::SetFalse
    );
    let enum_values = if boolean {
        Vec::new()
    } else {
        argument
            .get_possible_values()
            .into_iter()
            .map(|value| value.get_name().to_owned())
            .collect()
    };
    InterfaceParameter {
        name: name.into(),
        wire_type: if boolean {
            "boolean".into()
        } else if enum_values.is_empty() {
            "string".into()
        } else {
            "enum".into()
        },
        required: argument.is_required_set(),
        default: argument
            .get_default_values()
            .first()
            .map(|value| value.to_string_lossy().into_owned()),
        enum_values,
        aliases: Vec::new(),
        description: argument
            .get_help()
            .map(ToString::to_string)
            .unwrap_or_default(),
    }
}

fn cli_outcome_parameters_from_query_parser() -> Vec<InterfaceParameter> {
    work_item_outcome_query_command()
        .get_arguments()
        .map(cli_parameter_from_query_argument)
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InterfaceParameterSpec {
    pub canonical_name: &'static str,
    pub name: &'static str,
    pub wire_type: &'static str,
    pub required: bool,
    pub default: Option<&'static str>,
    pub enum_values: &'static [&'static str],
    pub aliases: &'static [&'static str],
    pub description: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkItemCoordinationParameterSpec {
    pub canonical_name: &'static str,
    pub name: &'static str,
    pub cli_name: Option<&'static str>,
    pub wire_type: &'static str,
    pub default: Option<&'static str>,
    pub enum_values: &'static [&'static str],
    pub minimum: Option<u64>,
    pub minimum_length: Option<u64>,
    pub description: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkItemCoordinationActionSpec {
    pub action: &'static str,
    pub required_parameters: &'static [&'static str],
    pub allowed_parameters: &'static [&'static str],
    pub action_required: bool,
    pub legacy_alias: bool,
}

static WORK_ITEM_COORDINATION_PARAMETERS: &[WorkItemCoordinationParameterSpec] = &[
    WorkItemCoordinationParameterSpec {
        canonical_name: "action",
        name: "action",
        cli_name: None,
        wire_type: "string",
        default: Some("inspect"),
        enum_values: &[],
        minimum: None,
        minimum_length: Some(1),
        description: "Explicit coordination operation; omission selects read-only inspect.",
    },
    WorkItemCoordinationParameterSpec {
        canonical_name: "registration",
        name: "registration",
        cli_name: Some("input"),
        wire_type: "object",
        default: None,
        enum_values: &[],
        minimum: None,
        minimum_length: None,
        description: "Strict Work Item worktree registration to persist.",
    },
    WorkItemCoordinationParameterSpec {
        canonical_name: "event",
        name: "event",
        cli_name: Some("input"),
        wire_type: "object",
        default: None,
        enum_values: &[],
        minimum: None,
        minimum_length: None,
        description: "Strict impact event to append.",
    },
    WorkItemCoordinationParameterSpec {
        canonical_name: "request",
        name: "request",
        cli_name: Some("input"),
        wire_type: "object",
        default: None,
        enum_values: &[],
        minimum: None,
        minimum_length: None,
        description: "Strict safe-pause request to append.",
    },
    WorkItemCoordinationParameterSpec {
        canonical_name: "attemptId",
        name: "attemptId",
        cli_name: Some("attempt"),
        wire_type: "string",
        default: None,
        enum_values: &[],
        minimum: None,
        minimum_length: Some(1),
        description: "Exact composition attempt whose result or cleanup remains unresolved.",
    },
    WorkItemCoordinationParameterSpec {
        canonical_name: "providerWorkItemId",
        name: "providerWorkItemId",
        cli_name: Some("id"),
        wire_type: "string",
        default: None,
        enum_values: &[],
        minimum: None,
        minimum_length: Some(1),
        description: "Provider Work Item whose declared outcome is being published.",
    },
    WorkItemCoordinationParameterSpec {
        canonical_name: "providerGeneration",
        name: "providerGeneration",
        cli_name: Some("generation"),
        wire_type: "integer",
        default: None,
        enum_values: &[],
        minimum: Some(1),
        minimum_length: None,
        description: "Current registration generation of providerWorkItemId.",
    },
    WorkItemCoordinationParameterSpec {
        canonical_name: "outcomeId",
        name: "outcomeId",
        cli_name: Some("outcome-id"),
        wire_type: "string",
        default: None,
        enum_values: &[],
        minimum: None,
        minimum_length: Some(1),
        description: "Declared provider outcome selected for publication.",
    },
    WorkItemCoordinationParameterSpec {
        canonical_name: "requestId",
        name: "requestId",
        cli_name: Some("request-id"),
        wire_type: "string",
        default: None,
        enum_values: &[],
        minimum: None,
        minimum_length: Some(1),
        description: "Safe-pause request identity to acknowledge.",
    },
    WorkItemCoordinationParameterSpec {
        canonical_name: "state",
        name: "state",
        cli_name: Some("state"),
        wire_type: "string",
        default: None,
        enum_values: &["acknowledged", "safely_paused", "unavailable", "expired"],
        minimum: None,
        minimum_length: Some(1),
        description: "Acknowledged pause-request state.",
    },
    WorkItemCoordinationParameterSpec {
        canonical_name: "workItemId",
        name: "workItemId",
        cli_name: Some("id"),
        wire_type: "string",
        default: None,
        enum_values: &[],
        minimum: None,
        minimum_length: Some(1),
        description: "Work Item being resumed; the legacy publish-outcome alias names its provider.",
    },
    WorkItemCoordinationParameterSpec {
        canonical_name: "generation",
        name: "generation",
        cli_name: Some("generation"),
        wire_type: "integer",
        default: None,
        enum_values: &[],
        minimum: Some(1),
        minimum_length: None,
        description: "Resume target generation; the legacy publish-outcome alias names its provider generation.",
    },
    WorkItemCoordinationParameterSpec {
        canonical_name: "eventId",
        name: "eventId",
        cli_name: Some("event-id"),
        wire_type: "string",
        default: None,
        enum_values: &[],
        minimum: None,
        minimum_length: Some(1),
        description: "Provider impact event identity; recovery resolves its provider from this immutable event.",
    },
    WorkItemCoordinationParameterSpec {
        canonical_name: "consumerWorkItemId",
        name: "consumerWorkItemId",
        cli_name: Some("consumer-work-item-id"),
        wire_type: "string",
        default: None,
        enum_values: &[],
        minimum: None,
        minimum_length: Some(1),
        description: "Consumer Work Item identity for recovery consumption.",
    },
    WorkItemCoordinationParameterSpec {
        canonical_name: "consumerGeneration",
        name: "consumerGeneration",
        cli_name: Some("consumer-generation"),
        wire_type: "integer",
        default: None,
        enum_values: &[],
        minimum: Some(1),
        minimum_length: None,
        description: "Current execution generation of consumerWorkItemId.",
    },
];

static WORK_ITEM_COORDINATION_ACTIONS: &[WorkItemCoordinationActionSpec] = &[
    WorkItemCoordinationActionSpec {
        action: "inspect",
        required_parameters: &[],
        allowed_parameters: &[],
        action_required: false,
        legacy_alias: false,
    },
    WorkItemCoordinationActionSpec {
        action: "inspect",
        required_parameters: &[],
        allowed_parameters: &[],
        action_required: true,
        legacy_alias: false,
    },
    WorkItemCoordinationActionSpec {
        action: "register",
        required_parameters: &["registration"],
        allowed_parameters: &["registration"],
        action_required: true,
        legacy_alias: false,
    },
    WorkItemCoordinationActionSpec {
        action: "report-impact",
        required_parameters: &["event"],
        allowed_parameters: &["event"],
        action_required: true,
        legacy_alias: false,
    },
    WorkItemCoordinationActionSpec {
        action: "publish-outcome",
        required_parameters: &["providerWorkItemId", "providerGeneration", "outcomeId"],
        allowed_parameters: &["providerWorkItemId", "providerGeneration", "outcomeId"],
        action_required: true,
        legacy_alias: false,
    },
    WorkItemCoordinationActionSpec {
        action: "publish-outcome",
        required_parameters: &["workItemId", "generation", "outcomeId"],
        allowed_parameters: &["workItemId", "generation", "outcomeId"],
        action_required: true,
        legacy_alias: true,
    },
    WorkItemCoordinationActionSpec {
        action: "request-pause",
        required_parameters: &["request"],
        allowed_parameters: &["request"],
        action_required: true,
        legacy_alias: false,
    },
    WorkItemCoordinationActionSpec {
        action: "pause-unknown-composition",
        required_parameters: &["workItemId", "attemptId"],
        allowed_parameters: &["workItemId", "attemptId"],
        action_required: true,
        legacy_alias: false,
    },
    WorkItemCoordinationActionSpec {
        action: "track-unknown-composition",
        required_parameters: &["workItemId", "attemptId"],
        allowed_parameters: &["workItemId", "attemptId"],
        action_required: true,
        legacy_alias: false,
    },
    WorkItemCoordinationActionSpec {
        action: "acknowledge",
        required_parameters: &["requestId", "state"],
        allowed_parameters: &["requestId", "state"],
        action_required: true,
        legacy_alias: false,
    },
    WorkItemCoordinationActionSpec {
        action: "resume",
        required_parameters: &["workItemId", "generation"],
        allowed_parameters: &["workItemId", "generation"],
        action_required: true,
        legacy_alias: false,
    },
    WorkItemCoordinationActionSpec {
        action: "recover",
        required_parameters: &["eventId", "consumerWorkItemId", "consumerGeneration"],
        allowed_parameters: &["eventId", "consumerWorkItemId", "consumerGeneration"],
        action_required: true,
        legacy_alias: false,
    },
];

pub fn work_item_coordination_parameter_specs() -> &'static [WorkItemCoordinationParameterSpec] {
    WORK_ITEM_COORDINATION_PARAMETERS
}

pub fn work_item_coordination_action_specs() -> &'static [WorkItemCoordinationActionSpec] {
    WORK_ITEM_COORDINATION_ACTIONS
}

pub fn work_item_coordination_action_values() -> Vec<&'static str> {
    let mut values = Vec::new();
    for spec in WORK_ITEM_COORDINATION_ACTIONS {
        if !values.contains(&spec.action) {
            values.push(spec.action);
        }
    }
    values
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutcomeInterfaceParameterSpec {
    pub canonical_name: String,
    pub name: String,
    pub wire_type: String,
    pub required: bool,
    pub default: Option<String>,
    pub enum_values: Vec<String>,
    pub aliases: Vec<String>,
    pub description: String,
}

fn cli_outcome_parameter_specs() -> Vec<OutcomeInterfaceParameterSpec> {
    cli_outcome_parameters_from_query_parser()
        .into_iter()
        .map(|parameter| OutcomeInterfaceParameterSpec {
            canonical_name: match parameter.name.as_str() {
                WORK_ITEM_OUTCOME_CLI_WORK_ITEM_ID => {
                    WORK_ITEM_OUTCOME_CANONICAL_WORK_ITEM_ID.into()
                }
                WORK_ITEM_OUTCOME_CLI_DISPLAY_TIMEZONE => {
                    WORK_ITEM_OUTCOME_CANONICAL_DISPLAY_TIMEZONE.into()
                }
                _ => parameter.name.clone(),
            },
            name: parameter.name,
            wire_type: parameter.wire_type,
            required: parameter.required,
            default: parameter.default,
            enum_values: parameter.enum_values,
            aliases: Vec::new(),
            description: parameter.description,
        })
        .collect()
}

fn mcp_outcome_parameter_from_cli(
    parameter: &OutcomeInterfaceParameterSpec,
) -> Option<OutcomeInterfaceParameterSpec> {
    if parameter.name == WORK_ITEM_OUTCOME_CLI_JSON {
        return None;
    }
    let identity = parameter.name == WORK_ITEM_OUTCOME_CLI_WORK_ITEM_ID;
    Some(OutcomeInterfaceParameterSpec {
        canonical_name: parameter.canonical_name.clone(),
        name: if identity {
            WORK_ITEM_OUTCOME_MCP_WORK_ITEM_ID.into()
        } else if parameter.canonical_name == WORK_ITEM_OUTCOME_CANONICAL_DISPLAY_TIMEZONE {
            WORK_ITEM_OUTCOME_MCP_DISPLAY_TIMEZONE.into()
        } else {
            parameter.name.clone()
        },
        wire_type: parameter.wire_type.clone(),
        required: parameter.required,
        default: parameter.default.clone(),
        enum_values: parameter.enum_values.clone(),
        aliases: if identity {
            vec![WORK_ITEM_OUTCOME_CLI_WORK_ITEM_ID.into()]
        } else {
            Vec::new()
        },
        description: parameter.description.clone(),
    })
}

fn mcp_only_outcome_delivery_progress_parameter() -> OutcomeInterfaceParameterSpec {
    OutcomeInterfaceParameterSpec {
        canonical_name: WORK_ITEM_OUTCOME_CANONICAL_DELIVERY_PROGRESS.into(),
        name: WORK_ITEM_OUTCOME_MCP_DELIVERY_PROGRESS.into(),
        wire_type: "object".into(),
        required: false,
        default: None,
        enum_values: Vec::new(),
        aliases: Vec::new(),
        description: "Identity-bound accepted-segment progress for an interrupted delivery.".into(),
    }
}

pub fn work_item_outcome_mcp_request_parameter_specs() -> Vec<OutcomeInterfaceParameterSpec> {
    let mut specs = cli_outcome_parameter_specs()
        .iter()
        .filter_map(mcp_outcome_parameter_from_cli)
        .collect::<Vec<_>>();
    let mcp_order = [
        WORK_ITEM_OUTCOME_MCP_WORK_ITEM_ID,
        WORK_ITEM_OUTCOME_MCP_LANGUAGE,
        WORK_ITEM_OUTCOME_MCP_VIEW,
        WORK_ITEM_OUTCOME_MCP_DISPLAY_TIMEZONE,
        WORK_ITEM_OUTCOME_MCP_DELIVERY,
    ];
    specs.sort_by_key(|spec| {
        mcp_order
            .iter()
            .position(|name| *name == spec.name)
            .unwrap_or(mcp_order.len())
    });
    specs.push(mcp_only_outcome_delivery_progress_parameter());
    specs
}

static CAPABILITY_SHOW_PARAMETERS: &[InterfaceParameterSpec] = &[
    InterfaceParameterSpec {
        canonical_name: "surface",
        name: "surface",
        wire_type: "enum",
        required: false,
        default: None,
        enum_values: CAPABILITY_SHOW_SURFACE_VALUES,
        aliases: &[],
        description: CAPABILITY_SHOW_SURFACE_DESCRIPTION,
    },
    InterfaceParameterSpec {
        canonical_name: "format",
        name: "format",
        wire_type: "enum",
        required: false,
        default: Some(CAPABILITY_SHOW_DEFAULT_FORMAT),
        enum_values: CAPABILITY_SHOW_FORMAT_VALUES,
        aliases: &[],
        description: CAPABILITY_SHOW_FORMAT_DESCRIPTION,
    },
    InterfaceParameterSpec {
        canonical_name: "language",
        name: "language",
        wire_type: "enum",
        required: false,
        default: Some(CAPABILITY_SHOW_DEFAULT_LANGUAGE),
        enum_values: CAPABILITY_SHOW_LANGUAGE_VALUES,
        aliases: &[],
        description: CAPABILITY_SHOW_LANGUAGE_DESCRIPTION,
    },
    InterfaceParameterSpec {
        canonical_name: "document",
        name: "document",
        wire_type: "enum",
        required: false,
        default: None,
        enum_values: &["first-start"],
        aliases: &[],
        description: "Read the public first-start procedure. Pass document alone.",
    },
];

pub fn work_item_outcome_interface_specs(
    surface: &str,
) -> Option<Vec<OutcomeInterfaceParameterSpec>> {
    match surface {
        "cli" => Some(cli_outcome_parameter_specs()),
        "mcp" => Some(work_item_outcome_mcp_request_parameter_specs()),
        _ => None,
    }
}

pub fn work_item_outcome_parameter_spec(
    surface: &str,
    name: &str,
) -> Option<OutcomeInterfaceParameterSpec> {
    work_item_outcome_interface_specs(surface)?
        .iter()
        .find(|spec| spec.name == name)
        .cloned()
}

pub fn work_item_outcome_parameter_spec_by_canonical(
    surface: &str,
    canonical_name: &str,
) -> Option<OutcomeInterfaceParameterSpec> {
    work_item_outcome_interface_specs(surface)?
        .iter()
        .find(|spec| spec.canonical_name == canonical_name)
        .cloned()
}

pub fn capability_show_interface_specs() -> &'static [InterfaceParameterSpec] {
    CAPABILITY_SHOW_PARAMETERS
}

pub fn capability_show_parameter_spec(name: &str) -> Option<&'static InterfaceParameterSpec> {
    CAPABILITY_SHOW_PARAMETERS
        .iter()
        .find(|spec| spec.name == name)
}

fn materialize_outcome_parameter(spec: &OutcomeInterfaceParameterSpec) -> InterfaceParameter {
    InterfaceParameter {
        name: spec.name.clone(),
        wire_type: spec.wire_type.clone(),
        required: spec.required,
        default: spec.default.clone(),
        enum_values: spec.enum_values.clone(),
        aliases: spec.aliases.clone(),
        description: spec.description.clone(),
    }
}

pub fn work_item_outcome_interface_description() -> InterfaceDescription {
    InterfaceDescription {
        schema_version: INTERFACE_DESCRIPTION_SCHEMA_VERSION,
        name: WORK_ITEM_OUTCOME_SURFACE.into(),
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        surfaces: [("cli", "argv"), ("mcp", "json-rpc")]
            .into_iter()
            .map(|(name, transport)| {
                let parameters = work_item_outcome_interface_specs(name)
                    .expect("known Outcome interface surface")
                    .iter()
                    .map(materialize_outcome_parameter)
                    .collect();
                InterfaceSurface {
                    name: name.into(),
                    transport: transport.into(),
                    parameters,
                }
            })
            .collect(),
    }
}

pub fn work_item_usage_import_interface_description() -> InterfaceDescription {
    let mut description = work_item_usage_record_interface_description();
    description.name = WORK_ITEM_USAGE_IMPORT_SURFACE.into();
    for surface in &mut description.surfaces {
        for parameter in &mut surface.parameters {
            parameter.description = match parameter.name.as_str() {
                "input" => WORK_ITEM_USAGE_IMPORT_INPUT_DESCRIPTION.into(),
                "request" => WORK_ITEM_USAGE_IMPORT_REQUEST_DESCRIPTION.into(),
                _ => parameter.description.clone(),
            };
        }
    }
    description
}

pub fn work_item_usage_record_interface_description() -> InterfaceDescription {
    InterfaceDescription {
        schema_version: INTERFACE_DESCRIPTION_SCHEMA_VERSION,
        name: WORK_ITEM_USAGE_RECORD_SURFACE.into(),
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        surfaces: vec![
            InterfaceSurface {
                name: "cli".into(),
                transport: "argv".into(),
                parameters: vec![
                    InterfaceParameter {
                        name: "repo".into(),
                        wire_type: "string".into(),
                        required: true,
                        default: None,
                        enum_values: Vec::new(),
                        aliases: Vec::new(),
                        description: "Repository path for current Runtime admission.".into(),
                    },
                    InterfaceParameter {
                        name: "input".into(),
                        wire_type: "string".into(),
                        required: true,
                        default: None,
                        enum_values: Vec::new(),
                        aliases: Vec::new(),
                        description: WORK_ITEM_USAGE_RECORD_INPUT_DESCRIPTION.into(),
                    },
                ],
            },
            InterfaceSurface {
                name: "mcp".into(),
                transport: "json-rpc".into(),
                parameters: vec![InterfaceParameter {
                    name: "request".into(),
                    wire_type: "object".into(),
                    required: true,
                    default: None,
                    enum_values: Vec::new(),
                    aliases: Vec::new(),
                    description: WORK_ITEM_USAGE_RECORD_REQUEST_DESCRIPTION.into(),
                }],
            },
        ],
    }
}

pub fn work_item_material_candidate_freeze_description() -> InterfaceDescription {
    let parameter =
        |name: &str, wire_type: &str, required: bool, description: &str| InterfaceParameter {
            name: name.into(),
            wire_type: wire_type.into(),
            required,
            description: description.into(),
            default: None,
            enum_values: Vec::new(),
            aliases: Vec::new(),
        };
    InterfaceDescription {
        schema_version: INTERFACE_DESCRIPTION_SCHEMA_VERSION,
        name: WORK_ITEM_MATERIAL_CANDIDATE_FREEZE_SURFACE.into(),
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        surfaces: vec![
            InterfaceSurface {
                name: "cli".into(),
                transport: "argv".into(),
                parameters: vec![
                    parameter(
                        "repo",
                        "string",
                        true,
                        "Repository path for source identity.",
                    ),
                    parameter("id", "string", true, "Active Work Item identifier."),
                    parameter(
                        "message",
                        "string",
                        false,
                        MATERIAL_CANDIDATE_MESSAGE_DESCRIPTION,
                    ),
                    parameter(
                        "apply",
                        "string",
                        false,
                        MATERIAL_CANDIDATE_APPLY_DESCRIPTION,
                    ),
                ],
            },
            InterfaceSurface {
                name: "mcp".into(),
                transport: "json-rpc".into(),
                parameters: vec![
                    parameter("workItemId", "string", true, "Active Work Item identifier."),
                    parameter(
                        "message",
                        "string",
                        false,
                        MATERIAL_CANDIDATE_MESSAGE_DESCRIPTION,
                    ),
                    parameter(
                        "apply",
                        "object",
                        false,
                        MATERIAL_CANDIDATE_APPLY_DESCRIPTION,
                    ),
                ],
            },
        ],
    }
}

pub fn work_item_material_review_plan_interface_description() -> InterfaceDescription {
    let parameter = |name: &str, required: bool, description: &str| InterfaceParameter {
        name: name.into(),
        wire_type: "string".into(),
        required,
        default: None,
        enum_values: Vec::new(),
        aliases: Vec::new(),
        description: description.into(),
    };
    InterfaceDescription {
        schema_version: INTERFACE_DESCRIPTION_SCHEMA_VERSION,
        name: WORK_ITEM_MATERIAL_REVIEW_PLAN_SURFACE.into(),
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        surfaces: vec![
            InterfaceSurface {
                name: "cli".into(),
                transport: "argv".into(),
                parameters: vec![
                    parameter("repo", true, "Repository path for source identity."),
                    parameter("id", true, "Active Work Item identifier."),
                ],
            },
            InterfaceSurface {
                name: "mcp".into(),
                transport: "json-rpc".into(),
                parameters: vec![parameter(
                    "workItemId",
                    true,
                    "Active Work Item identifier in the repository bound to this MCP request.",
                )],
            },
        ],
    }
}

pub fn work_item_material_review_record_interface_description() -> InterfaceDescription {
    let parameter =
        |name: &str, wire_type: &str, required: bool, description: &str| InterfaceParameter {
            name: name.into(),
            wire_type: wire_type.into(),
            required,
            default: None,
            enum_values: Vec::new(),
            aliases: Vec::new(),
            description: description.into(),
        };
    InterfaceDescription {
        schema_version: INTERFACE_DESCRIPTION_SCHEMA_VERSION,
        name: WORK_ITEM_MATERIAL_REVIEW_RECORD_SURFACE.into(),
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        surfaces: vec![
            InterfaceSurface {
                name: "cli".into(),
                transport: "argv".into(),
                parameters: vec![
                    parameter(
                        "repo",
                        "string",
                        true,
                        "Repository path for Runtime admission.",
                    ),
                    parameter("id", "string", true, "Active Work Item identifier."),
                    parameter(
                        "input",
                        "string",
                        true,
                        "Strict typed decision JSON; reviewer identity is self-declared and does not prove human, provider, or release approval.",
                    ),
                ],
            },
            InterfaceSurface {
                name: "mcp".into(),
                transport: "json-rpc".into(),
                parameters: vec![
                    parameter("workItemId", "string", true, "Active Work Item identifier."),
                    parameter(
                        "decision",
                        "object",
                        true,
                        "Strict typed decision object; reviewer identity is self-declared and does not prove human, provider, or release approval.",
                    ),
                ],
            },
        ],
    }
}

fn audit_interface_description(surface: &str, export: bool) -> InterfaceDescription {
    let fields = [
        (
            "workItemId",
            "work-item-id",
            "string",
            "Exact Work Item ID.",
        ),
        (
            "from",
            "from",
            "string",
            "Inclusive RFC3339 Runtime recordedAt.",
        ),
        (
            "to",
            "to",
            "string",
            "Exclusive RFC3339 Runtime recordedAt.",
        ),
        (
            "reportedModel",
            "reported-model",
            "string",
            "Exact reported model.",
        ),
        ("actor", "actor", "string", "Exact actor."),
        ("eventType", "event-type", "string", "Exact event type."),
        (
            "limit",
            "limit",
            "integer",
            "Page limit from 1 to 100; default 50.",
        ),
        ("cursor", "cursor", "string", "Opaque source-bound cursor."),
        (
            "displayTimezone",
            "display-timezone",
            "string",
            "IANA display timezone.",
        ),
    ];
    let make =
        |name: &str, wire_type: &str, required: bool, description: &str| InterfaceParameter {
            name: name.into(),
            wire_type: wire_type.into(),
            required,
            default: None,
            enum_values: Vec::new(),
            aliases: Vec::new(),
            description: description.into(),
        };
    let mut cli = vec![make("repo", "string", true, "Repository path.")];
    cli.extend(
        fields
            .iter()
            .map(|(_, cli_name, kind, description)| make(cli_name, kind, false, description)),
    );
    if export {
        cli.push(make(
            "output",
            "string",
            false,
            "File export is unavailable without a verified destination. Omit for the existing console report.",
        ));
    }
    let mut surfaces = vec![InterfaceSurface {
        name: "cli".into(),
        transport: "argv".into(),
        parameters: cli,
    }];
    if !export {
        surfaces.push(InterfaceSurface {
            name: "mcp".into(),
            transport: "json-rpc".into(),
            parameters: fields
                .iter()
                .map(|(mcp_name, _, kind, description)| {
                    let mut parameter = make(mcp_name, kind, false, description);
                    if *mcp_name == "limit" {
                        parameter.default = Some("50".into());
                    }
                    parameter
                })
                .collect(),
        });
    }
    InterfaceDescription {
        schema_version: INTERFACE_DESCRIPTION_SCHEMA_VERSION,
        name: surface.into(),
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        surfaces,
    }
}

fn portable_evidence_interface_description() -> InterfaceDescription {
    let parameter =
        |name: &str, wire_type: &str, required: bool, description: &str| InterfaceParameter {
            name: name.into(),
            wire_type: wire_type.into(),
            required,
            default: None,
            enum_values: Vec::new(),
            aliases: Vec::new(),
            description: description.into(),
        };
    let cli = vec![
        parameter("repo", "string", true, "Repository path."),
        parameter(
            "input",
            "string",
            true,
            "Local portable evidence file; its source remains unverified.",
        ),
        parameter(
            "work-item",
            "string",
            false,
            "Consumer Work Item; optional for inspection.",
        ),
    ];
    let mcp = vec![
        parameter(
            "input",
            "string",
            true,
            "Local portable evidence file in the bound repository context.",
        ),
        parameter(
            "workItemId",
            "string",
            false,
            "Consumer Work Item; optional for inspection.",
        ),
    ];
    InterfaceDescription {
        schema_version: INTERFACE_DESCRIPTION_SCHEMA_VERSION,
        name: PORTABLE_EVIDENCE_PLAN_SURFACE.into(),
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        surfaces: vec![
            InterfaceSurface {
                name: "cli".into(),
                transport: "argv".into(),
                parameters: cli,
            },
            InterfaceSurface {
                name: "mcp".into(),
                transport: "json-rpc".into(),
                parameters: mcp,
            },
        ],
    }
}

pub const MCP_TASK_CALLER_DESCRIPTION: &str =
    "Explicit request-scoped metadata; does not authenticate a human or grant authority.";

pub fn mcp_task_caller_tool(name: &str) -> bool {
    [
        "work_item_hosted_handoff_register",
        "work_item_status",
        "work_item_start",
        "evidence_bundle_plan",
        "preflight",
        "verify",
        "work_item_controls",
        "work_item_ordinary_cleanup",
        "work_item_parallel",
        "work_item_settle_archive",
        "work_item_material_review_record",
        "work_item_recover",
        "work_item_reopen",
        "work_item_recover_selected_lineage",
        WORK_ITEM_MATERIAL_CANDIDATE_PRESERVE_TOOL,
        WORK_ITEM_MATERIAL_CANDIDATE_FREEZE_TOOL,
    ]
    .contains(&name)
}

pub fn interface_description_for_surface(surface: &str) -> Option<InterfaceDescription> {
    let mut description = match surface {
        WORK_ITEM_OUTCOME_SURFACE => Some(work_item_outcome_interface_description()),
        WORK_ITEM_USAGE_RECORD_SURFACE => Some(work_item_usage_record_interface_description()),
        WORK_ITEM_USAGE_IMPORT_SURFACE => Some(work_item_usage_import_interface_description()),
        WORK_ITEM_MATERIAL_CANDIDATE_PRESERVE_SURFACE => {
            let mut description = work_item_material_review_plan_interface_description();
            description.name = WORK_ITEM_MATERIAL_CANDIDATE_PRESERVE_SURFACE.into();
            Some(description)
        }
        WORK_ITEM_MATERIAL_CANDIDATE_FREEZE_SURFACE => {
            Some(work_item_material_candidate_freeze_description())
        }
        WORK_ITEM_MATERIAL_REVIEW_PLAN_SURFACE => {
            Some(work_item_material_review_plan_interface_description())
        }
        WORK_ITEM_MATERIAL_REVIEW_RECORD_SURFACE => {
            Some(work_item_material_review_record_interface_description())
        }
        PORTABLE_EVIDENCE_PLAN_SURFACE => Some(portable_evidence_interface_description()),
        AUDIT_QUERY_SURFACE => Some(audit_interface_description(surface, false)),
        AUDIT_EXPORT_SURFACE => Some(audit_interface_description(surface, true)),
        _ => None,
    }?;
    if description
        .mcp_tool_name()
        .is_some_and(|name| mcp_task_caller_tool(&name))
        && let Some(surface) = description
            .surfaces
            .iter_mut()
            .find(|surface| surface.name == "mcp")
    {
        surface.parameters.push(InterfaceParameter {
            name: "taskCaller".into(),
            wire_type: "object".into(),
            required: false,
            description: MCP_TASK_CALLER_DESCRIPTION.into(),
            default: None,
            enum_values: Vec::new(),
            aliases: Vec::new(),
        });
    }
    Some(description)
}

fn localized_labels(language: &str) -> (&'static str, &'static str, &'static str, &'static str) {
    match language {
        "zh" | "zh-CN" => ("接口事实", "传输", "参数", "类型"),
        "ja" => ("インターフェース事実", "トランスポート", "パラメータ", "型"),
        _ => ("Interface facts", "Transport", "Parameters", "Type"),
    }
}

fn localized_required(language: &str) -> &'static str {
    match language {
        "zh" | "zh-CN" => "必填",
        "ja" => "必須",
        _ => "Required",
    }
}

fn localized_default(language: &str) -> &'static str {
    match language {
        "zh" | "zh-CN" => "默认",
        "ja" => "既定値",
        _ => "Default",
    }
}

fn localized_enum(language: &str) -> &'static str {
    match language {
        "zh" | "zh-CN" => "枚举",
        "ja" => "列挙",
        _ => "Enum",
    }
}

fn localized_aliases(language: &str) -> &'static str {
    match language {
        "zh" | "zh-CN" => "别名",
        "ja" => "別名",
        _ => "Aliases",
    }
}

fn localized_invariant_note(language: &str) -> &'static str {
    match language {
        "zh" | "zh-CN" => "参数名、类型、必填性、默认值和枚举值是结构化事实；本描述不授予权限。",
        "ja" => {
            "パラメータ名、型、必須性、既定値、列挙値は構造化された事実であり、この説明は権限を与えません。"
        }
        _ => {
            "Names, types, requiredness, defaults, and enum values are structured facts; this description grants no authority."
        }
    }
}

pub fn render_interface_description_markdown(
    description: &InterfaceDescription,
    language: &str,
) -> String {
    let language = normalize_work_item_outcome_language(language);
    let (title, transport_label, parameters_label, type_label) = localized_labels(language);
    let required_label = localized_required(language);
    let default_label = localized_default(language);
    let enum_label = localized_enum(language);
    let aliases_label = localized_aliases(language);
    let mut output = String::new();
    output.push_str(&format!(
        "<!-- AI_COCKPIT_INTERFACE_FACTS:BEGIN {} -->\n",
        description.name
    ));
    output.push_str(&format!("### {}: `{}`\n\n", title, description.name));
    output.push_str(&format!(
        "- Schema: `v{}`\n- Runtime: `ai-cockpit --version`\n- {}\n\n",
        description.schema_version,
        localized_invariant_note(language)
    ));
    for surface in &description.surfaces {
        output.push_str(&format!(
            "#### `{}` · {}: `{}`\n\n",
            surface.name, transport_label, surface.transport
        ));
        output.push_str(&format!(
            "| {} | {} | {} | {} | {} | {} |\n| --- | --- | --- | --- | --- | --- |\n",
            parameters_label, type_label, required_label, default_label, enum_label, aliases_label
        ));
        for parameter in &surface.parameters {
            let default = parameter.default.as_deref().unwrap_or("—");
            let enum_values = if parameter.enum_values.is_empty() {
                "—".into()
            } else {
                parameter.enum_values.join(" | ")
            };
            let aliases = if parameter.aliases.is_empty() {
                "—".into()
            } else {
                parameter.aliases.join(" | ")
            };
            output.push_str(&format!(
                "| `{}` | `{}` | `{}` | `{}` | `{}` | `{}` |\n",
                parameter.name,
                parameter.wire_type,
                if parameter.required { "yes" } else { "no" },
                default,
                enum_values,
                aliases
            ));
        }
        output.push('\n');
    }
    output.push_str(&format!(
        "<!-- AI_COCKPIT_INTERFACE_FACTS:END {} -->\n",
        description.name
    ));
    output
}
