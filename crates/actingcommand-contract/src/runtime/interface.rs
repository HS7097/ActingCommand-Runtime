// SPDX-License-Identifier: AGPL-3.0-only

//! The unified interface's request table (Workflow #389, model v2.2.3 section 2; slice U-1).
//!
//! Every request reaches the Runtime through one door. Which part of the interface a request
//! belongs to depends only on its kind and, for `PublishFact` and `PublishFacts`, on the family of
//! its fact keys (section 2.6). The table is static, names every kind and has no catch-all row. The
//! door that reads it is later work: U-2 binds each connection to its channel and only marks, U-6
//! refuses by channel and by the installed Lab options (section 4.2). `RuntimeRequest::validate`
//! never consults this table: the host builds internal (Agent, Adapter) lease requests and
//! validates them too (section 3.1), and they never pass the door.

use super::RuntimeOperation;
use crate::codes::ReceiptCode;
use crate::outcome::Code;
use crate::{EventSource, FactKeyFamily, FactObservation, fact_key_family};
use serde::de::{self, Deserializer};
use serde::{Deserialize, Serialize, Serializer};

/// The channel a connection is bound to (section 3.2): one of the three counters of the general
/// interface, or the Lab channel. Each front end names its own channel when it connects;
/// nothing infers it from a request's content.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeChannel {
    /// `actingctl`, and the installer and scripts that run it.
    Cli,
    /// `actingctl mcp-serve`.
    Mcp,
    /// The console.
    Ui,
    /// The Lab module, `actinglab`.
    Lab,
}

/// The counter that handed a Lab request over to the Lab module (section 3.2 rule 7, section 5.2).
/// Only the forwarding counter program sets it, and only on the Lab channel; a Lab module run
/// directly has none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChannelVia {
    Mcp,
    Ui,
}

impl crate::outcome::VocabularyToken for RuntimeChannel {
    const VOCABULARY: &'static str = "channel";

    fn token(self) -> &'static str {
        self.as_str()
    }
}

/// The counter that forwarded a request, as `runtime_shutdown_accepted` says who asked; the
/// tokens are the wire's spellings.
impl crate::outcome::VocabularyToken for ChannelVia {
    const VOCABULARY: &'static str = "channel_via";

    fn token(self) -> &'static str {
        match self {
            Self::Mcp => "mcp",
            Self::Ui => "ui",
        }
    }
}

impl RuntimeChannel {
    /// The channel's spelling on the wire and in the ledger.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Cli => "cli",
            Self::Mcp => "mcp",
            Self::Ui => "ui",
            Self::Lab => "lab",
        }
    }
}

/// Where a request came from (Workflow #434; `contracts/lab-two-entries.md` §4.1): one word of a
/// closed list of six, compared byte for byte (UTF-8) and written exactly as [`Self::as_str`]
/// gives it. This is the one place the six words are written: `crates/lab-ops` converts its own
/// type into this one, so the recordings and the installation journal write these strings. Since
/// LAB-6S1a (`runtime-client` 8) a connection on the Lab channel may declare one of the five Lab
/// words in `BindChannel`; `UI` is the console's, implied by the `ui` channel and never declared.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Initiator {
    /// `UI`: the console on the `ui` entry; implied by its channel, never declared.
    Ui,
    /// `Lab-CLI`: `actinglab.exe` started from a command line, by a person or a script.
    LabCli,
    /// `Lab-MCP`: `actinglab-mcp.exe`, for an MCP client.
    LabMcp,
    /// `Lab-制包`: the Lab process the UI starts for its authoring workbench.
    LabAuthoring,
    /// `Lab-救急`: a Lab process the UI starts outside its workbench.
    LabRescue,
    /// `Lab-看门狗`: `actingwatch.exe`.
    LabWatchdog,
}

impl Initiator {
    /// The six words, in the contract's order (§4.1).
    pub const ALL: [Self; 6] = [
        Self::Ui,
        Self::LabCli,
        Self::LabMcp,
        Self::LabAuthoring,
        Self::LabRescue,
        Self::LabWatchdog,
    ];

    /// The word, exactly as the contract writes it.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ui => "UI",
            Self::LabCli => "Lab-CLI",
            Self::LabMcp => "Lab-MCP",
            Self::LabAuthoring => "Lab-制包",
            Self::LabRescue => "Lab-救急",
            Self::LabWatchdog => "Lab-看门狗",
        }
    }

    /// Whether a `lab` connection may declare this word in `BindChannel` (LAB-6S1a): every word
    /// but `UI`, which only the `ui` channel implies.
    pub const fn is_lab_word(self) -> bool {
        !matches!(self, Self::Ui)
    }

    /// The initiator `word` names, compared byte for byte: no trimming, no case folding.
    pub fn from_word(word: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|initiator| initiator.as_str() == word)
    }
}

impl Serialize for Initiator {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for Initiator {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let word = String::deserialize(deserializer)?;
        Self::from_word(&word).ok_or_else(|| de::Error::unknown_variant(&word, &INITIATOR_WORDS))
    }
}

/// The six words, for a decoder's refusal.
static INITIATOR_WORDS: [&str; 6] = [
    Initiator::Ui.as_str(),
    Initiator::LabCli.as_str(),
    Initiator::LabMcp.as_str(),
    Initiator::LabAuthoring.as_str(),
    Initiator::LabRescue.as_str(),
    Initiator::LabWatchdog.as_str(),
];

/// `BindChannel.initiator` as a client sent it (Workflow #434 LAB-6S1a). Any string decodes, so a
/// word outside the six is refused `invalid_bind_channel` by the request's shape check, as the
/// contract says, and the connection is not dropped for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct DeclaredInitiator(String);

impl DeclaredInitiator {
    /// The initiator the declaration names, when it is one of the six words (byte for byte).
    pub fn initiator(&self) -> Option<Initiator> {
        Initiator::from_word(&self.0)
    }
}

impl From<Initiator> for DeclaredInitiator {
    fn from(initiator: Initiator) -> Self {
        Self(initiator.as_str().to_owned())
    }
}

/// What one connection is bound to (section 3.2; U-2): its channel and, on the Lab channel only,
/// the counter that forwarded the work, or (Workflow #434 LAB-6S1a) the initiator it declared. The
/// Runtime keeps it in memory for the connection's lifetime and tags every request of the
/// connection with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ChannelBinding {
    pub channel: RuntimeChannel,
    pub via: Option<ChannelVia>,
    /// Workflow #434 LAB-6S1a: the word a `lab` connection declared, one of the five Lab words;
    /// `None` on every other binding (the `ui` entry's `UI` is implied by its channel).
    pub initiator: Option<Initiator>,
}

impl ChannelBinding {
    /// A binding without `via` and without an initiator.
    pub const fn new(channel: RuntimeChannel) -> Self {
        Self {
            channel,
            via: None,
            initiator: None,
        }
    }

    /// Whether `BindChannel` may carry this binding: `via` only on the Lab channel (section 3.2
    /// rule 7); an initiator (Workflow #434 LAB-6S1a) only on the Lab channel, without `via`, and
    /// only one of the five Lab words, never `UI`.
    pub const fn is_valid(self) -> bool {
        let on_lab = matches!(self.channel, RuntimeChannel::Lab);
        match self.initiator {
            None => self.via.is_none() || on_lab,
            Some(initiator) => on_lab && self.via.is_none() && initiator.is_lab_word(),
        }
    }

    /// The binding a `BindChannel{channel, via?, initiator?}` asks for, when its initiator, if it
    /// names one, is one of the six words and the binding [`Self::is_valid`]; `None` otherwise,
    /// which is `invalid_bind_channel` (Workflow #434 LAB-6S1a).
    pub fn requested(
        channel: RuntimeChannel,
        via: Option<ChannelVia>,
        initiator: Option<&DeclaredInitiator>,
    ) -> Option<Self> {
        let initiator = match initiator.map(DeclaredInitiator::initiator) {
            // A word outside the six.
            Some(None) => return None,
            named => named.flatten(),
        };
        let binding = Self {
            channel,
            via,
            initiator,
        };
        binding.is_valid().then_some(binding)
    }

    /// Workflow #434 LAB-6S2-M (`contracts/lab-two-entries.md` §2.4, the map M): the binding the
    /// Runtime records for a request whose envelope's source is `source` on a connection with
    /// this binding. Until LAB-6S2-E a program that binds `lab` with its word keeps the envelope it
    /// sent on 0.12.58, and the Runtime records the channel that program's binding had then: on a
    /// `lab` binding that declares one of the five Lab words, a request from the Lab is `lab`,
    /// with `via` `mcp` under the word of the Lab's MCP server; a request with any other client
    /// envelope is `mcp` under that word and `cli` under every other word, without `via`. The
    /// recorded binding names no initiator. Every other binding (`lab` without a word, with or
    /// without `via`, `cli`, `mcp`, `ui`, and the one an unbound connection's first request
    /// makes) is recorded as it is. No binding is recorded as `ui` that is not bound to `ui`.
    pub const fn recorded(self, source: EventSource) -> Self {
        let mcp_server = match (self.channel, self.initiator) {
            (RuntimeChannel::Lab, Some(initiator)) if initiator.is_lab_word() => {
                matches!(initiator, Initiator::LabMcp)
            }
            _ => return self,
        };
        match (source, mcp_server) {
            (EventSource::Lab, true) => Self {
                channel: RuntimeChannel::Lab,
                via: Some(ChannelVia::Mcp),
                initiator: None,
            },
            (EventSource::Lab, false) => Self::new(RuntimeChannel::Lab),
            (_, true) => Self::new(RuntimeChannel::Mcp),
            (_, false) => Self::new(RuntimeChannel::Cli),
        }
    }
}

/// One of the two Lab options of the installer page (section 4): option one, authoring, and option
/// two, debugging. They are independent; Lab is installed when either is chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LabOption {
    Authoring,
    Debugging,
}

/// The block a request kind belongs to (section 2.1): the only column the door decides by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InterfaceBlock {
    /// Accepted on every connection, bound or not, Lab installed or not.
    Handshake,
    /// What normal operation needs: the three counters accept it whether or not Lab is
    /// installed.
    General,
    /// What one Lab option opens, on the Lab channel only.
    Lab(LabOption),
    // Workflow #434 LAB-6S4a (0.12.63): the blocks `Retired` (the approval request) and `Compat`
    // (`InstallTransition`) went with their last kinds.
}

/// What a request does (section 2.2). Descriptive only: the block decides whether it is accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InterfaceClass {
    Read,
    Instruction,
    Operation,
}

/// One row of the request table (section 2.2, section 2.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct InterfaceClassification {
    pub block: InterfaceBlock,
    /// `None` for the handshake, which has no class.
    pub class: Option<InterfaceClass>,
    /// Whether the ledger's write-request boundary G14 (#383) records the request, and with
    /// it a refusal of it. A pure query is answered without any record.
    pub g14_copied: bool,
}

impl InterfaceClassification {
    const fn new(block: InterfaceBlock, class: Option<InterfaceClass>, g14_copied: bool) -> Self {
        Self {
            block,
            class,
            g14_copied,
        }
    }
}

const HANDSHAKE: InterfaceClassification =
    InterfaceClassification::new(InterfaceBlock::Handshake, None, false);
const GENERAL_QUERY: InterfaceClassification =
    InterfaceClassification::new(InterfaceBlock::General, Some(InterfaceClass::Read), false);
const GENERAL_RECORDED_READ: InterfaceClassification =
    InterfaceClassification::new(InterfaceBlock::General, Some(InterfaceClass::Read), true);
const GENERAL_INSTRUCTION: InterfaceClassification = InterfaceClassification::new(
    InterfaceBlock::General,
    Some(InterfaceClass::Instruction),
    true,
);
const AUTHORING_QUERY: InterfaceClassification = InterfaceClassification::new(
    InterfaceBlock::Lab(LabOption::Authoring),
    Some(InterfaceClass::Read),
    false,
);
const AUTHORING_RECORDED_READ: InterfaceClassification = InterfaceClassification::new(
    InterfaceBlock::Lab(LabOption::Authoring),
    Some(InterfaceClass::Read),
    true,
);
const AUTHORING_INSTRUCTION: InterfaceClassification = InterfaceClassification::new(
    InterfaceBlock::Lab(LabOption::Authoring),
    Some(InterfaceClass::Instruction),
    true,
);
const AUTHORING_OPERATION: InterfaceClassification = InterfaceClassification::new(
    InterfaceBlock::Lab(LabOption::Authoring),
    Some(InterfaceClass::Operation),
    true,
);
const DEBUGGING_OPERATION: InterfaceClassification = InterfaceClassification::new(
    InterfaceBlock::Lab(LabOption::Debugging),
    Some(InterfaceClass::Operation),
    true,
);

macro_rules! runtime_operation_kinds {
    ($($kind:ident),+ $(,)?) => {
        /// The kind of a [`RuntimeOperation`] without its payload, named as its variant: the
        /// key of the request table.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum RuntimeOperationKind {
            $($kind),+
        }

        impl RuntimeOperationKind {
            /// Every kind, in declaration order.
            pub const ALL: &'static [Self] = &[$(Self::$kind),+];
        }
    };
}

runtime_operation_kinds! {
    Health,
    RequestShutdown,
    Status,
    ProjectInterface,
    ProjectPolicyInputIdentity,
    MonitorStatus,
    RuntimeFactSnapshot,
    InstanceFactSnapshot,
    PerformanceStatus,
    FactRefreshStatus,
    ScheduleExplanation,
    StartReport,
    ConfigureMonitor,
    ClearMonitor,
    AcquireLease,
    QueueLease,
    PollQueuedLease,
    CancelQueuedLease,
    CancelContainedTask,
    RenewLease,
    ReleaseLease,
    ObserveReadonly,
    RecognizeArtifact,
    ObserveContainedPage,
    RunContainedLabOperation,
    CaptureSequence,
    SafeReset,
    ApplicationLifecycle,
    ControlEmulatorInstance,
    DiscoverInstances,
    PauseScheduling,
    ResumeScheduling,
    SelfCheckInstance,
    DrillRecoveryLadder,
    RunContainedTask,
    Input,
    PublishFact,
    PublishFacts,
    QueryEvents,
    ReadMaterial,
    SubscribeEvents,
    RegisterDiagnosticSignature,
    MatchDiagnosticSignatures,
    RetireDiagnosticSignature,
    DebugPackage,
    ExportEvidence,
    RecordAuthoringEvent,
    RecordDebugEvent,
    ReleaseLabPin,
    RecordClientAction,
    PrepareStrategicReport,
    ProjectPolicyForward,
    AssessPredictiveMaintenance,
    CompileProposal,
    PromoteProposal,
    ApplyResourceTargets,
    ResourceTargetView,
    ConfigureSettings,
    BindChannel,
    LoadPack,
    UnloadPack,
    // Workflow #429 R-0 (register §1.213): the player workbench's kinds.
    RunInstanceTask,
    StopInstanceRun,
    EditPackSchedule,
    EditResourceTarget,
    RoutineSummary,
    // Workflow #429 R-0c (register §1.216): the pack schedule's read view.
    PackScheduleView,
    // Workflow #429 R-7a (register §1.233): the player hold's two kinds.
    AcquirePlayerHold,
    ReleasePlayerHold,
    // Workflow #432 AGT-1b (register §1.246): a person's test of the delivery to a channel.
    AgentWakeTest,
    // Workflow #463 V3 (register §1.383): one application's goals, read and set by name.
    GoalView,
    EditGoal,
    // Workflow #455 RR4b-1 (register §1.557): the goal page in pages.
    GoalPageView,
    // Workflow #513 B1-1a: a change of one instance's configuration entry while the Runtime runs.
    ApplyInstanceChange,
    // Workflow #392 (`runtime-client` 22): how the frame gate judges a frame of a size on an
    // instance.
    DisplayRuleView,
    // POOL-VIEW (`runtime-client` 23): one application's pools read now.
    PoolView,
    // Workflow #515 FOCUS-READ (`runtime-client` 31): what is in front of one instance's device
    // now.
    ForegroundView,
    // Workflow #468 S4b (`runtime-client` 32): one page of a window's runs, read by the ledger's
    // run index.
    QueryRuns,
    // Realtime S2 (`runtime-client` 33): a takeover's realtime state.
    RealtimeControl,
    // The console's live view, S0 (`runtime-client` 34): the four requests of a view.
    OpenLiveView,
    RenewLiveView,
    CloseLiveView,
    LiveViewStatus,
    LiveViewControl,
    // A pause lifted by hand (`runtime-client` 36).
    LiftTaskPause,
    // Workflow #285 (`runtime-client` 56): a ledger hold made, let go or taken in, and every hold
    // read.
    LedgerHold,
    LedgerHoldView,
    // Workflow #285 (`runtime-client` 58): what was reclaimed of the records of some runs.
    ReclaimedRuns,
}

impl RuntimeOperationKind {
    /// The kind's row of the request table: section 2.2 for the kinds of v0.11.6, section 2.3 for
    /// the new ones, with the v2.2.2 correction (section 14.2): writing resource targets and every
    /// fact key family are general instructions. `PublishFact` and `PublishFacts` take their block
    /// from their keys' family ([`RuntimeOperation::interface_class`]); every family is general.
    pub const fn interface_class(self) -> InterfaceClassification {
        match self {
            // The handshake: `Health` and `BindChannel` (the identity card went with Workflow #434
            // LAB-6S4a).
            Self::Health | Self::BindChannel => HANDSHAKE,
            // General reads answered without any record.
            Self::Status
            | Self::MonitorStatus
            | Self::RuntimeFactSnapshot
            | Self::InstanceFactSnapshot
            | Self::PerformanceStatus
            | Self::FactRefreshStatus
            | Self::ScheduleExplanation
            | Self::StartReport
            | Self::ProjectInterface
            | Self::QueryEvents
            | Self::SubscribeEvents
            | Self::ReadMaterial
            | Self::ResourceTargetView
            // Workflow #429 R-0: the routine summary, a general read from memory.
            | Self::RoutineSummary
            // Workflow #429 R-0c: the pack schedule's read view, a general read (not through
            // G14).
            | Self::PackScheduleView
            // Workflow #463 V3: the goal page, a general read that records nothing.
            | Self::GoalView
            // Workflow #455 RR4b-1: the goal page in pages, a general read that records nothing.
            | Self::GoalPageView
            // Workflow #392: the rule a frame is judged under, a general read that records
            // nothing; on the UI list.
            | Self::DisplayRuleView
            // POOL-VIEW: an application's pools read now, a general read that records nothing;
            // on the UI list.
            | Self::PoolView
            // Workflow #515 FOCUS-READ: what is in front of an instance's device now, a general
            // read that records nothing; not on the UI list.
            | Self::ForegroundView
            // Workflow #468 S4b: one page of a window's runs, a general read that records nothing,
            // as `QueryEvents`; not on the UI list.
            | Self::QueryRuns
            // The console's live view, S0: the renew, the close and the status of a view, general
            // reads that record nothing of their own; on the UI list.
            | Self::RenewLiveView
            | Self::CloseLiveView
            | Self::LiveViewStatus
            // Workflow #285: every ledger hold, a general read from memory that records nothing; on
            // the UI list.
            | Self::LedgerHoldView
            // Workflow #285: what was reclaimed of some runs' records, a general read that records
            // nothing; on the UI list.
            | Self::ReclaimedRuns => GENERAL_QUERY,
            // General reads that record: looking at frames, instance discovery and (the console's
            // live view, S5, `ledger` 20) the open of a view, on the UI list.
            Self::ObserveReadonly
            | Self::CaptureSequence
            | Self::DiscoverInstances
            | Self::OpenLiveView => GENERAL_RECORDED_READ,
            // General instructions: the Runtime itself does the work.
            Self::PauseScheduling
            | Self::ResumeScheduling
            | Self::ConfigureMonitor
            | Self::ClearMonitor
            | Self::RequestShutdown
            | Self::RecordClientAction
            | Self::PublishFact
            | Self::PublishFacts
            | Self::ApplyResourceTargets
            | Self::ConfigureSettings
            // Workflow #429 A.2 R-0: what the workbench needs without the Lab. Its new kinds act
            // only on what is bound to the instance; emulator control, the self-check and the
            // assigned application's start and stop already do (moved from option two; the
            // origin gates of `RuntimeRequest::validate` stayed until Workflow #434 LAB-6S1b).
            // Workflow #429 R-7a (register §1.233, R-7a §6.2): the player hold's two kinds, which
            // every counter and the Lab channel send (Alice's ruling 135; R-14 must keep the Lab
            // channel taking them from U-6).
            | Self::AcquirePlayerHold
            | Self::ReleasePlayerHold
            // Workflow #432 AGT-1b: the Runtime sends the test message itself.
            | Self::AgentWakeTest
            | Self::RunInstanceTask
            | Self::StopInstanceRun
            | Self::EditPackSchedule
            | Self::EditResourceTarget
            // Workflow #463 V3: one value of the goal page, written as a fact the Runtime checks.
            | Self::EditGoal
            | Self::ControlEmulatorInstance
            | Self::SelfCheckInstance
            | Self::ApplicationLifecycle
            // Workflow #513 B1-1a: the Runtime reads its own configuration again and changes one
            // instance by it, as `ConfigureSettings` changes a setting; not on the UI list.
            | Self::ApplyInstanceChange
            // One window's control; the Runtime holds the lease and performs the gesture.
            | Self::LiveViewControl
            // A pause lifted by hand (`runtime-client` 36): the Runtime records the lift and
            // admits the pair again; on the UI list.
            | Self::LiftTaskPause
            // Workflow #285 (`runtime-client` 56): the Runtime writes the holds itself; on the UI
            // list.
            | Self::LedgerHold => GENERAL_INSTRUCTION,
            // Option one, authoring: the agent planning session and the packaging tools (Workflow
            // #513 A3 retired the agent dispatcher's three instructions and its read).
            Self::PromoteProposal
            | Self::PrepareStrategicReport
            | Self::AssessPredictiveMaintenance => AUTHORING_INSTRUCTION,
            Self::ProjectPolicyForward
            | Self::ObserveContainedPage
            | Self::RecognizeArtifact
            | Self::MatchDiagnosticSignatures
            | Self::DebugPackage
            | Self::ExportEvidence => AUTHORING_RECORDED_READ,
            Self::ProjectPolicyInputIdentity | Self::CompileProposal => AUTHORING_QUERY,
            Self::RecordAuthoringEvent => AUTHORING_OPERATION,
            // Option two, debugging: what only the Runtime itself could do before.
            Self::RunContainedTask
            | Self::Input
            | Self::AcquireLease
            | Self::QueueLease
            | Self::PollQueuedLease
            | Self::RenewLease
            | Self::ReleaseLease
            | Self::CancelQueuedLease
            | Self::SafeReset
            | Self::RunContainedLabOperation
            | Self::CancelContainedTask
            // Workflow #390 DRILL-1: a ladder drill, an option-two operation.
            | Self::DrillRecoveryLadder
            | Self::RegisterDiagnosticSignature
            | Self::RetireDiagnosticSignature
            | Self::RecordDebugEvent
            | Self::ReleaseLabPin
            | Self::LoadPack
            | Self::UnloadPack
            // Realtime S2: a takeover's realtime state, an option-two operation the Lab's takeover
            // sends (later slices); not on the UI list.
            | Self::RealtimeControl => DEBUGGING_OPERATION,
        }
    }
}

/// Workflow #434 LAB-6S3 (`contracts/lab-two-entries.md` §3): the UI list, whether the `ui`
/// channel takes a request of `kind` beside the handshake (`Health`, `BindChannel`). A static
/// table: no roles, users or tokens. It equals the operation table's `ui_kinds`
/// (`contracts/lab-operations.json`), the transitional `RecordClientAction` included. On `ui` a
/// `ConfigureSettings` also needs every change's key within the console's tiers, which the
/// Runtime's gate checks (§2.3 step 5); every other kind is refused there. Workflow #455 T1-R
/// (0.12.60): `ApplyResourceTargets` joins the list, the one write of the resource target
/// document that `ResourceTargetView` reads. Workflow #463 V3 (0.12.61): `GoalView` and
/// `EditGoal` join it, the goal page the console's Goals tab reads and writes. Workflow #455 RR4b-1
/// (0.12.104): `GoalPageView` joins it, the goal page's records and options in pages. Workflow #392
/// (0.12.137): `DisplayRuleView` joins it, how the frame gate judges a frame of a size. POOL-VIEW
/// (`runtime-client` 23): `PoolView` joins it, an application's pools read now. Workflow #468 S5
/// (0.12.181; the coordinator's ruling of 12-20): `QueryRuns` joins it, one page of a window's
/// runs by the run index, which the operations `runs`, `diagnose` and `report export` send, so
/// that each of them stays whole on this entry. The console's live view, S0 (0.12.181; the
/// coordinator's rulings of 12-20): `OpenLiveView`, `RenewLiveView`, `CloseLiveView` and
/// `LiveViewStatus` join it, the four requests of a view, before the console sends them. A pause
/// lifted by hand (0.12.183; the coordinator's rulings of 12-20 on lifting a pause by hand):
/// `LiftTaskPause` joins it before the console sends it. Workflow #285 (0.12.206): `LedgerHold` and
/// `LedgerHoldView` join it before the console sends them, a ledger hold made or let go and every hold
/// read; and `ReclaimedRuns`, which the operations `runs`, `run show`, `run evidence` and `report
/// export` send, so that each of them stays whole on this entry.
pub const fn ui_allows(kind: RuntimeOperationKind) -> bool {
    use RuntimeOperationKind as Kind;
    matches!(
        kind,
        // Reads the console sends today.
        Kind::Status
            | Kind::RuntimeFactSnapshot
            | Kind::ScheduleExplanation
            | Kind::StartReport
            | Kind::QueryEvents
            | Kind::ReadMaterial
            | Kind::DiscoverInstances
            | Kind::ObserveReadonly
            // So that the operation `status` is whole on this entry.
            | Kind::MonitorStatus
            // Reads on the list before the console uses them.
            | Kind::InstanceFactSnapshot
            | Kind::PerformanceStatus
            | Kind::FactRefreshStatus
            | Kind::RoutineSummary
            | Kind::ResourceTargetView
            | Kind::PackScheduleView
            | Kind::CaptureSequence
            // Writes the console sends today.
            | Kind::PauseScheduling
            | Kind::ResumeScheduling
            | Kind::ControlEmulatorInstance
            | Kind::SelfCheckInstance
            | Kind::RequestShutdown
            | Kind::ApplicationLifecycle
            | Kind::ConfigureSettings
            | Kind::StopInstanceRun
            | Kind::EditPackSchedule
            // A write on the list before the console sends it (Workflow #455 T1-R): the whole
            // resource target document, with its `expected_version`.
            | Kind::ApplyResourceTargets
            // Workflow #463 V3: the goal page's read and its one-value write, on the list before
            // the console sends them.
            | Kind::GoalView
            | Kind::EditGoal
            // Workflow #455 RR4b-1: the goal page in pages, on the list before the console sends
            // it.
            | Kind::GoalPageView
            // Workflow #392 (`runtime-client` 22; the coordinator's rulings of 12-05): how the
            // frame gate judges a frame of a size, a read that records nothing, whose first
            // reader is the console.
            | Kind::DisplayRuleView
            // POOL-VIEW (`runtime-client` 23): an application's pools read now, a read that
            // records nothing, whose first reader is the console's resource bar.
            | Kind::PoolView
            // Workflow #468 S5 (0.12.181; the coordinator's ruling of 12-20): a window's runs by
            // the run index, a read that records nothing, so that the operations `runs`,
            // `diagnose` and `report export`, which send it, stay whole on this entry.
            | Kind::QueryRuns
            // The console's live view, S0 (`runtime-client` 34; the coordinator's rulings of
            // 12-20): the four requests of a view, reads, on the list before the console sends
            // them; S2 (0.12.182) serves them, and since S5 (0.12.194) an open is recorded.
            | Kind::OpenLiveView
            | Kind::RenewLiveView
            | Kind::CloseLiveView
            | Kind::LiveViewStatus
            // Device window control only; the raw lease, input and debugging kinds stay off.
            | Kind::LiveViewControl
            // A pause lifted by hand (`runtime-client` 36; the coordinator's rulings of 12-20 on
            // lifting a pause by hand, item 11): a write on the list before the console sends it,
            // so that a button of the console needs no change of the Runtime.
            | Kind::LiftTaskPause
            // Workflow #285 (`runtime-client` 56): what a person marks to be left where it is, a
            // write and its read, on the list before the console sends them.
            | Kind::LedgerHold
            | Kind::LedgerHoldView
            // Workflow #285 (`runtime-client` 58): what was reclaimed of some runs' records, a read
            // that records nothing, so that the operations `runs`, `run show` and `run evidence`,
            // which send it, stay whole on this entry.
            | Kind::ReclaimedRuns
            // Writes on the list before they are built.
            | Kind::RunInstanceTask
            | Kind::EditResourceTarget
            | Kind::AcquirePlayerHold
            | Kind::ReleasePlayerHold
            // Transitional: the console's button trace, until LAB-7 takes it off the list.
            | Kind::RecordClientAction
    )
}

impl RuntimeOperationKind {
    /// Workflow #378 A4 (model section 7.2, review L1): the success code a completed receipt of
    /// this kind carries, one per kind. A kind that never answers completed has none: its
    /// receipt carries the info code of its state instead (a granted lease or an accepted
    /// shutdown is admitted, a waiting lease is queued, a cancelled queue entry is cancelled, a
    /// contained page observation is observed). The kinds of section 2.3 get theirs from the
    /// slices that add their behaviour: `BindChannel` from U-2; the other four from U-3 and U-4,
    /// refused until then.
    pub const fn success_code(self) -> Option<Code> {
        match self {
            Self::Health => Some(ReceiptCode::HealthCompleted.code()),
            Self::Status => Some(ReceiptCode::StatusCompleted.code()),
            Self::ProjectInterface => Some(ReceiptCode::ProjectInterfaceCompleted.code()),
            Self::ProjectPolicyInputIdentity => {
                Some(ReceiptCode::ProjectPolicyInputIdentityCompleted.code())
            }
            Self::MonitorStatus => Some(ReceiptCode::MonitorStatusCompleted.code()),
            Self::RuntimeFactSnapshot => Some(ReceiptCode::RuntimeFactSnapshotCompleted.code()),
            Self::InstanceFactSnapshot => Some(ReceiptCode::InstanceFactSnapshotCompleted.code()),
            // Workflow #385 P-m (register §1.61 W15).
            Self::PerformanceStatus => Some(ReceiptCode::PerformanceStatusCompleted.code()),
            // Workflow #384 D2-S5 (register §1.68).
            Self::FactRefreshStatus => Some(ReceiptCode::FactRefreshStatusCompleted.code()),
            // Workflow #386 SR-6b, MCP-19a (register §1.143).
            Self::ScheduleExplanation => Some(ReceiptCode::ScheduleExplanationCompleted.code()),
            // Workflow #421 INST-2 (#421 deploy design §4).
            Self::StartReport => Some(ReceiptCode::StartReportCompleted.code()),
            Self::ConfigureMonitor => Some(ReceiptCode::ConfigureMonitorCompleted.code()),
            Self::ClearMonitor => Some(ReceiptCode::ClearMonitorCompleted.code()),
            Self::CancelContainedTask => Some(ReceiptCode::CancelContainedTaskCompleted.code()),
            Self::RenewLease => Some(ReceiptCode::RenewLeaseCompleted.code()),
            Self::ReleaseLease => Some(ReceiptCode::ReleaseLeaseCompleted.code()),
            Self::ObserveReadonly => Some(ReceiptCode::ObserveReadonlyCompleted.code()),
            Self::RecognizeArtifact => Some(ReceiptCode::RecognizeArtifactCompleted.code()),
            Self::RunContainedLabOperation => {
                Some(ReceiptCode::RunContainedLabOperationCompleted.code())
            }
            Self::CaptureSequence => Some(ReceiptCode::CaptureSequenceCompleted.code()),
            Self::SafeReset => Some(ReceiptCode::SafeResetCompleted.code()),
            Self::ApplicationLifecycle => Some(ReceiptCode::ApplicationLifecycleCompleted.code()),
            Self::ControlEmulatorInstance => {
                Some(ReceiptCode::ControlEmulatorInstanceCompleted.code())
            }
            Self::DiscoverInstances => Some(ReceiptCode::DiscoverInstancesCompleted.code()),
            Self::PauseScheduling => Some(ReceiptCode::PauseSchedulingCompleted.code()),
            Self::ResumeScheduling => Some(ReceiptCode::ResumeSchedulingCompleted.code()),
            Self::SelfCheckInstance => Some(ReceiptCode::SelfCheckInstanceCompleted.code()),
            // Workflow #390 DRILL-1.
            Self::DrillRecoveryLadder => Some(ReceiptCode::DrillRecoveryLadderCompleted.code()),
            Self::RunContainedTask => Some(ReceiptCode::RunContainedTaskCompleted.code()),
            Self::Input => Some(ReceiptCode::InputCompleted.code()),
            Self::PublishFact => Some(ReceiptCode::PublishFactCompleted.code()),
            Self::PublishFacts => Some(ReceiptCode::PublishFactsCompleted.code()),
            Self::QueryEvents => Some(ReceiptCode::QueryEventsCompleted.code()),
            Self::ReadMaterial => Some(ReceiptCode::ReadMaterialCompleted.code()),
            Self::SubscribeEvents => Some(ReceiptCode::SubscribeEventsCompleted.code()),
            Self::RegisterDiagnosticSignature => {
                Some(ReceiptCode::RegisterDiagnosticSignatureCompleted.code())
            }
            Self::MatchDiagnosticSignatures => {
                Some(ReceiptCode::MatchDiagnosticSignaturesCompleted.code())
            }
            Self::RetireDiagnosticSignature => {
                Some(ReceiptCode::RetireDiagnosticSignatureCompleted.code())
            }
            Self::DebugPackage => Some(ReceiptCode::DebugPackageCompleted.code()),
            Self::ExportEvidence => Some(ReceiptCode::ExportEvidenceCompleted.code()),
            Self::RecordAuthoringEvent => Some(ReceiptCode::RecordAuthoringEventCompleted.code()),
            Self::RecordDebugEvent => Some(ReceiptCode::RecordDebugEventCompleted.code()),
            Self::ReleaseLabPin => Some(ReceiptCode::ReleaseLabPinCompleted.code()),
            Self::RecordClientAction => Some(ReceiptCode::RecordClientActionCompleted.code()),
            Self::PrepareStrategicReport => {
                Some(ReceiptCode::PrepareStrategicReportCompleted.code())
            }
            Self::ProjectPolicyForward => Some(ReceiptCode::ProjectPolicyForwardCompleted.code()),
            Self::AssessPredictiveMaintenance => {
                Some(ReceiptCode::AssessPredictiveMaintenanceCompleted.code())
            }
            Self::CompileProposal => Some(ReceiptCode::CompileProposalCompleted.code()),
            Self::PromoteProposal => Some(ReceiptCode::PromoteProposalCompleted.code()),
            Self::ApplyResourceTargets => Some(ReceiptCode::ApplyResourceTargetsCompleted.code()),
            Self::ResourceTargetView => Some(ReceiptCode::ResourceTargetViewCompleted.code()),
            Self::ConfigureSettings => Some(ReceiptCode::ConfigureSettingsCompleted.code()),
            // Workflow #389 U-2.
            Self::BindChannel => Some(ReceiptCode::BindChannelCompleted.code()),
            Self::RequestShutdown
            | Self::AcquireLease
            | Self::QueueLease
            | Self::PollQueuedLease
            | Self::CancelQueuedLease
            | Self::ObserveContainedPage => None,
            Self::LoadPack | Self::UnloadPack => None,
            // Workflow #429 R-0: each gets its success code with its behaviour.
            Self::RunInstanceTask | Self::EditResourceTarget => None,
            // Workflow #429 R-12 (register §1.264).
            Self::RoutineSummary => Some(ReceiptCode::RoutineSummaryCompleted.code()),
            // Workflow #429 R-6 (register §1.302).
            Self::StopInstanceRun => Some(ReceiptCode::StopInstanceRunCompleted.code()),
            // Workflow #429 R-8 (register §1.308).
            Self::EditPackSchedule => Some(ReceiptCode::EditPackScheduleCompleted.code()),
            Self::PackScheduleView => Some(ReceiptCode::PackScheduleViewCompleted.code()),
            // Workflow #429 R-7a: registered with the shapes; R-7b first answers completed.
            Self::AcquirePlayerHold => Some(ReceiptCode::AcquirePlayerHoldCompleted.code()),
            Self::ReleasePlayerHold => Some(ReceiptCode::ReleasePlayerHoldCompleted.code()),
            // Workflow #432 AGT-1b.
            Self::AgentWakeTest => Some(ReceiptCode::AgentWakeTestCompleted.code()),
            // Workflow #463 V3 (register §1.383).
            Self::GoalView => Some(ReceiptCode::GoalViewCompleted.code()),
            Self::EditGoal => Some(ReceiptCode::EditGoalCompleted.code()),
            // Workflow #455 RR4b-1 (register §1.557).
            Self::GoalPageView => Some(ReceiptCode::GoalPageViewCompleted.code()),
            // Workflow #513 B1-1a.
            Self::ApplyInstanceChange => Some(ReceiptCode::ApplyInstanceChangeCompleted.code()),
            // Workflow #392 (`runtime-client` 22).
            Self::DisplayRuleView => Some(ReceiptCode::DisplayRuleViewCompleted.code()),
            // POOL-VIEW (`runtime-client` 23).
            Self::PoolView => Some(ReceiptCode::PoolViewCompleted.code()),
            // Workflow #515 FOCUS-READ (`runtime-client` 31).
            Self::ForegroundView => Some(ReceiptCode::ForegroundViewCompleted.code()),
            // Workflow #468 S4b (`runtime-client` 32).
            Self::QueryRuns => Some(ReceiptCode::QueryRunsCompleted.code()),
            // Realtime S2 (`runtime-client` 33).
            Self::RealtimeControl => Some(ReceiptCode::RealtimeControlCompleted.code()),
            // The console's live view (`runtime-client` 34): S0 gave the four requests their
            // shapes, S2 (since 0.12.182) serves them, each with its success code.
            Self::OpenLiveView => Some(ReceiptCode::OpenLiveViewCompleted.code()),
            Self::RenewLiveView => Some(ReceiptCode::RenewLiveViewCompleted.code()),
            Self::CloseLiveView => Some(ReceiptCode::CloseLiveViewCompleted.code()),
            Self::LiveViewStatus => Some(ReceiptCode::LiveViewStatusCompleted.code()),
            Self::LiveViewControl => Some(ReceiptCode::LiveViewControlCompleted.code()),
            // A pause lifted by hand (`runtime-client` 36).
            Self::LiftTaskPause => Some(ReceiptCode::LiftTaskPauseCompleted.code()),
            // Workflow #285 (`runtime-client` 56).
            Self::LedgerHold => Some(ReceiptCode::LedgerHoldCompleted.code()),
            Self::LedgerHoldView => Some(ReceiptCode::LedgerHoldViewCompleted.code()),
            // Workflow #285 (`runtime-client` 58).
            Self::ReclaimedRuns => Some(ReceiptCode::ReclaimedRunsCompleted.code()),
        }
    }
}

impl FactKeyFamily {
    /// The block a publication of this family belongs to (section 2.6 with section 14.2): every
    /// family is a general instruction, which the three counters send.
    pub const fn interface_class(self) -> InterfaceClassification {
        match self {
            Self::PriorityOffset
            | Self::RemedyChoices
            | Self::PackSchedule
            | Self::InstanceInformation => GENERAL_INSTRUCTION,
        }
    }
}

impl RuntimeOperation {
    /// This operation's kind.
    pub const fn kind(&self) -> RuntimeOperationKind {
        use RuntimeOperationKind as Kind;
        match self {
            Self::Health => Kind::Health,
            Self::RequestShutdown { .. } => Kind::RequestShutdown,
            Self::Status { .. } => Kind::Status,
            Self::ProjectInterface { .. } => Kind::ProjectInterface,
            Self::ProjectPolicyInputIdentity { .. } => Kind::ProjectPolicyInputIdentity,
            Self::MonitorStatus => Kind::MonitorStatus,
            Self::RuntimeFactSnapshot { .. } => Kind::RuntimeFactSnapshot,
            Self::InstanceFactSnapshot { .. } => Kind::InstanceFactSnapshot,
            Self::PerformanceStatus { .. } => Kind::PerformanceStatus,
            Self::FactRefreshStatus => Kind::FactRefreshStatus,
            Self::ScheduleExplanation { .. } => Kind::ScheduleExplanation,
            Self::StartReport { .. } => Kind::StartReport,
            Self::ConfigureMonitor { .. } => Kind::ConfigureMonitor,
            Self::ClearMonitor { .. } => Kind::ClearMonitor,
            Self::AcquireLease { .. } => Kind::AcquireLease,
            Self::QueueLease { .. } => Kind::QueueLease,
            Self::PollQueuedLease { .. } => Kind::PollQueuedLease,
            Self::CancelQueuedLease { .. } => Kind::CancelQueuedLease,
            Self::CancelContainedTask { .. } => Kind::CancelContainedTask,
            Self::RenewLease { .. } => Kind::RenewLease,
            Self::ReleaseLease { .. } => Kind::ReleaseLease,
            Self::ObserveReadonly { .. } => Kind::ObserveReadonly,
            Self::RecognizeArtifact { .. } => Kind::RecognizeArtifact,
            Self::ObserveContainedPage { .. } => Kind::ObserveContainedPage,
            Self::RunContainedLabOperation { .. } => Kind::RunContainedLabOperation,
            Self::CaptureSequence { .. } => Kind::CaptureSequence,
            Self::SafeReset { .. } => Kind::SafeReset,
            Self::ApplicationLifecycle { .. } => Kind::ApplicationLifecycle,
            Self::ControlEmulatorInstance { .. } => Kind::ControlEmulatorInstance,
            Self::DiscoverInstances => Kind::DiscoverInstances,
            Self::PauseScheduling { .. } => Kind::PauseScheduling,
            Self::ResumeScheduling { .. } => Kind::ResumeScheduling,
            Self::SelfCheckInstance { .. } => Kind::SelfCheckInstance,
            Self::DrillRecoveryLadder { .. } => Kind::DrillRecoveryLadder,
            Self::RunContainedTask { .. } => Kind::RunContainedTask,
            Self::Input { .. } => Kind::Input,
            Self::PublishFact { .. } => Kind::PublishFact,
            Self::PublishFacts { .. } => Kind::PublishFacts,
            Self::QueryEvents { .. } => Kind::QueryEvents,
            Self::ReadMaterial { .. } => Kind::ReadMaterial,
            Self::SubscribeEvents { .. } => Kind::SubscribeEvents,
            Self::RegisterDiagnosticSignature { .. } => Kind::RegisterDiagnosticSignature,
            Self::MatchDiagnosticSignatures { .. } => Kind::MatchDiagnosticSignatures,
            Self::RetireDiagnosticSignature { .. } => Kind::RetireDiagnosticSignature,
            Self::DebugPackage { .. } => Kind::DebugPackage,
            Self::ExportEvidence { .. } => Kind::ExportEvidence,
            Self::RecordAuthoringEvent { .. } => Kind::RecordAuthoringEvent,
            Self::RecordDebugEvent { .. } => Kind::RecordDebugEvent,
            Self::ReleaseLabPin { .. } => Kind::ReleaseLabPin,
            Self::RecordClientAction { .. } => Kind::RecordClientAction,
            Self::PrepareStrategicReport { .. } => Kind::PrepareStrategicReport,
            Self::ProjectPolicyForward { .. } => Kind::ProjectPolicyForward,
            Self::AssessPredictiveMaintenance { .. } => Kind::AssessPredictiveMaintenance,
            Self::CompileProposal { .. } => Kind::CompileProposal,
            Self::PromoteProposal { .. } => Kind::PromoteProposal,
            Self::ApplyResourceTargets { .. } => Kind::ApplyResourceTargets,
            Self::ResourceTargetView { .. } => Kind::ResourceTargetView,
            Self::ConfigureSettings { .. } => Kind::ConfigureSettings,
            Self::BindChannel { .. } => Kind::BindChannel,
            Self::LoadPack { .. } => Kind::LoadPack,
            Self::UnloadPack { .. } => Kind::UnloadPack,
            Self::RunInstanceTask { .. } => Kind::RunInstanceTask,
            Self::StopInstanceRun { .. } => Kind::StopInstanceRun,
            Self::EditPackSchedule { .. } => Kind::EditPackSchedule,
            Self::EditResourceTarget { .. } => Kind::EditResourceTarget,
            Self::RoutineSummary { .. } => Kind::RoutineSummary,
            Self::PackScheduleView { .. } => Kind::PackScheduleView,
            Self::AcquirePlayerHold { .. } => Kind::AcquirePlayerHold,
            Self::ReleasePlayerHold { .. } => Kind::ReleasePlayerHold,
            Self::AgentWakeTest { .. } => Kind::AgentWakeTest,
            Self::GoalView { .. } => Kind::GoalView,
            Self::EditGoal { .. } => Kind::EditGoal,
            Self::GoalPageView { .. } => Kind::GoalPageView,
            Self::ApplyInstanceChange { .. } => Kind::ApplyInstanceChange,
            Self::DisplayRuleView { .. } => Kind::DisplayRuleView,
            Self::PoolView { .. } => Kind::PoolView,
            Self::ForegroundView { .. } => Kind::ForegroundView,
            Self::QueryRuns { .. } => Kind::QueryRuns,
            Self::RealtimeControl { .. } => Kind::RealtimeControl,
            Self::OpenLiveView { .. } => Kind::OpenLiveView,
            Self::RenewLiveView { .. } => Kind::RenewLiveView,
            Self::CloseLiveView { .. } => Kind::CloseLiveView,
            Self::LiveViewStatus { .. } => Kind::LiveViewStatus,
            Self::LiveViewControl { .. } => Kind::LiveViewControl,
            Self::LiftTaskPause { .. } => Kind::LiftTaskPause,
            Self::LedgerHold { .. } => Kind::LedgerHold,
            Self::LedgerHoldView => Kind::LedgerHoldView,
            Self::ReclaimedRuns { .. } => Kind::ReclaimedRuns,
        }
    }

    /// Workflow #389 section 2: this request's row of the request table. A fact publication takes
    /// the block of its keys' family (section 2.6): `RuntimeRequest::validate` refuses an
    /// observation that mixes families, so the first key decides; every other request takes its
    /// kind's row.
    pub fn interface_class(&self) -> InterfaceClassification {
        if let Self::PublishFact { record } = self {
            return fact_key_family(&record.key).interface_class();
        }
        if let Self::PublishFacts { observation } = self {
            return observation_key_family(observation).interface_class();
        }
        self.kind().interface_class()
    }
}

/// The key family of a publication: its first key's. `FactObservation::validate` refuses an
/// observation without a record; such an observation counts as "every other key".
fn observation_key_family(observation: &FactObservation) -> FactKeyFamily {
    observation
        .records
        .first()
        .map_or(FactKeyFamily::InstanceInformation, |record| {
            fact_key_family(&record.key)
        })
}

#[cfg(test)]
mod tests {
    use super::InterfaceBlock::{General, Handshake, Lab};
    use super::InterfaceClass::{Instruction, Operation, Read};
    use super::LabOption::{Authoring, Debugging};
    use super::*;
    use crate::{
        EventActor, EventSource, FactRecord, FactScope, IdentifierIssuer, LeaseToken,
        PackLoadEntry, PackRegistryKey, RuntimeRequest, priority_offset_fact_key,
    };

    /// TU-1's expected row of each kind, from section 2.2 (the 58 kinds of v0.11.6) and section 2.3
    /// (the new kinds), with section 14.2: `ApplyResourceTargets` and every fact key family are
    /// general.
    fn expected(kind: RuntimeOperationKind) -> (InterfaceBlock, Option<InterfaceClass>, bool) {
        use super::RuntimeOperationKind as K;
        match kind {
            // section 2.2 handshake.
            K::Health => (Handshake, None, false),
            // section 2.2 general reads.
            K::Status => (General, Some(Read), false),
            K::MonitorStatus => (General, Some(Read), false),
            K::RuntimeFactSnapshot => (General, Some(Read), false),
            // Workflow #389 MCP-4 (register W2): one instance's facts, a general read that
            // records nothing.
            K::InstanceFactSnapshot => (General, Some(Read), false),
            // Workflow #385 P-m (register §1.61 W15): the shadow measurement's status, a general
            // read from memory that records nothing.
            K::PerformanceStatus => (General, Some(Read), false),
            // Workflow #384 D2-S5 (register §1.68): the fact refresh's waiting keys, a general
            // read from memory that records nothing (UIM §2.3, the D2 S5 transition query).
            K::FactRefreshStatus => (General, Some(Read), false),
            // Workflow #386 SR-6b, MCP-19a (register §1.143, §3 W5): the latest evaluation's
            // not-run explanation, a general read from memory that records nothing.
            K::ScheduleExplanation => (General, Some(Read), false),
            // Workflow #421 INST-2 (#421 deploy design §4): the Runtime's report of its own
            // start, a general read from memory that records nothing.
            K::StartReport => (General, Some(Read), false),
            K::ProjectInterface => (General, Some(Read), false),
            K::QueryEvents => (General, Some(Read), false),
            K::SubscribeEvents => (General, Some(Read), false),
            K::ReadMaterial => (General, Some(Read), false),
            K::ResourceTargetView => (General, Some(Read), false),
            K::ObserveReadonly => (General, Some(Read), true),
            K::CaptureSequence => (General, Some(Read), true),
            K::DiscoverInstances => (General, Some(Read), true),
            // section 2.2 general instructions.
            K::PauseScheduling => (General, Some(Instruction), true),
            K::ResumeScheduling => (General, Some(Instruction), true),
            K::ConfigureMonitor => (General, Some(Instruction), true),
            K::ClearMonitor => (General, Some(Instruction), true),
            K::RequestShutdown => (General, Some(Instruction), true),
            K::RecordClientAction => (General, Some(Instruction), true),
            // section 2.2 by key family, every family general since section 14.2.
            K::PublishFact => (General, Some(Instruction), true),
            K::PublishFacts => (General, Some(Instruction), true),
            // section 14.2: writing resource targets is a general instruction.
            K::ApplyResourceTargets => (General, Some(Instruction), true),
            // Workflow #387 D1b (model v1.2 §5.6): changing a setting while running is a general
            // instruction the three counters send, recorded through G14.
            K::ConfigureSettings => (General, Some(Instruction), true),
            // section 2.2 option one, authoring.
            K::PromoteProposal => (Lab(Authoring), Some(Instruction), true),
            K::PrepareStrategicReport => (Lab(Authoring), Some(Instruction), true),
            K::AssessPredictiveMaintenance => (Lab(Authoring), Some(Instruction), true),
            K::ProjectPolicyForward => (Lab(Authoring), Some(Read), true),
            K::ProjectPolicyInputIdentity => (Lab(Authoring), Some(Read), false),
            K::CompileProposal => (Lab(Authoring), Some(Read), false),
            K::ObserveContainedPage => (Lab(Authoring), Some(Read), true),
            K::RecognizeArtifact => (Lab(Authoring), Some(Read), true),
            K::MatchDiagnosticSignatures => (Lab(Authoring), Some(Read), true),
            K::DebugPackage => (Lab(Authoring), Some(Read), true),
            K::ExportEvidence => (Lab(Authoring), Some(Read), true),
            K::RecordAuthoringEvent => (Lab(Authoring), Some(Operation), true),
            // section 2.2 option two, debugging.
            K::RunContainedTask => (Lab(Debugging), Some(Operation), true),
            K::Input => (Lab(Debugging), Some(Operation), true),
            K::AcquireLease => (Lab(Debugging), Some(Operation), true),
            K::QueueLease => (Lab(Debugging), Some(Operation), true),
            K::PollQueuedLease => (Lab(Debugging), Some(Operation), true),
            K::RenewLease => (Lab(Debugging), Some(Operation), true),
            K::ReleaseLease => (Lab(Debugging), Some(Operation), true),
            K::CancelQueuedLease => (Lab(Debugging), Some(Operation), true),
            K::SafeReset => (Lab(Debugging), Some(Operation), true),
            // Workflow #429 A.2 R-0: the assigned application's start and stop, emulator
            // control and the self-check act only on what is bound to the instance, so the
            // workbench sends them without the Lab: general instructions (were option two).
            K::ApplicationLifecycle => (General, Some(Instruction), true),
            K::RunContainedLabOperation => (Lab(Debugging), Some(Operation), true),
            K::CancelContainedTask => (Lab(Debugging), Some(Operation), true),
            K::ControlEmulatorInstance => (General, Some(Instruction), true),
            K::SelfCheckInstance => (General, Some(Instruction), true),
            // Workflow #390 DRILL-1 (forced compromise T-08): the ladder drill is an option-two
            // operation (FCM: "CLI ↔ MCP option-two tools"), recorded through G14.
            K::DrillRecoveryLadder => (Lab(Debugging), Some(Operation), true),
            K::RegisterDiagnosticSignature => (Lab(Debugging), Some(Operation), true),
            K::RetireDiagnosticSignature => (Lab(Debugging), Some(Operation), true),
            K::RecordDebugEvent => (Lab(Debugging), Some(Operation), true),
            K::ReleaseLabPin => (Lab(Debugging), Some(Operation), true),
            // section 2.3 new kinds (Workflow #434 LAB-6S4a: the retired approval request, the
            // compatibility kind `InstallTransition` and the upgrade state's two kinds are gone).
            K::BindChannel => (Handshake, None, false),
            K::LoadPack => (Lab(Debugging), Some(Operation), true),
            K::UnloadPack => (Lab(Debugging), Some(Operation), true),
            // Workflow #429 A.2 R-0: the workbench's kinds. The four writes are general
            // instructions recorded through G14; the routine summary is a general read from
            // memory that records nothing.
            K::RunInstanceTask => (General, Some(Instruction), true),
            K::StopInstanceRun => (General, Some(Instruction), true),
            K::EditPackSchedule => (General, Some(Instruction), true),
            K::EditResourceTarget => (General, Some(Instruction), true),
            K::RoutineSummary => (General, Some(Read), false),
            // Workflow #429 R-0c: the pack schedule's read view, a general read that records
            // nothing.
            K::PackScheduleView => (General, Some(Read), false),
            // Workflow #429 R-7a (register §1.233, R-7a §6.2): the player hold's two kinds are
            // general instructions recorded through G14.
            K::AcquirePlayerHold => (General, Some(Instruction), true),
            K::ReleasePlayerHold => (General, Some(Instruction), true),
            // Workflow #432 AGT-1b (register §1.246): a general instruction recorded through G14
            // (until Workflow #434 LAB-6S1b with the same origin gate as a pause).
            K::AgentWakeTest => (General, Some(Instruction), true),
            // Workflow #463 V3 (register §1.383): the goal page is a general read that records
            // nothing; its one-value write a general instruction recorded through G14.
            K::GoalView => (General, Some(Read), false),
            K::EditGoal => (General, Some(Instruction), true),
            // Workflow #455 RR4b-1 (register §1.557): the goal page in pages, a general read that
            // records nothing.
            K::GoalPageView => (General, Some(Read), false),
            // Workflow #513 B1-1a: a change of one instance's entry, a general instruction
            // recorded through G14 when it is applied.
            K::ApplyInstanceChange => (General, Some(Instruction), true),
            // Workflow #392 (`runtime-client` 22): the rule a frame is judged under, a general read
            // that records nothing.
            K::DisplayRuleView => (General, Some(Read), false),
            // POOL-VIEW (`runtime-client` 23): an application's pools read now, a general read
            // that records nothing.
            K::PoolView => (General, Some(Read), false),
            // Workflow #515 FOCUS-READ (`runtime-client` 31): what is in front of an instance's
            // device now, a general read that records nothing.
            K::ForegroundView => (General, Some(Read), false),
            // Workflow #468 S4b (`runtime-client` 32): one page of a window's runs, a general read
            // that records nothing.
            K::QueryRuns => (General, Some(Read), false),
            // Realtime S2 (`runtime-client` 33): a takeover's realtime state, an option-two
            // operation recorded through G14.
            K::RealtimeControl => (Lab(Debugging), Some(Operation), true),
            // The console's live view, S0 (`runtime-client` 34): the four requests of a view,
            // general reads; the open is recorded since S5 (`ledger` 20), the others are not.
            K::OpenLiveView => (General, Some(Read), true),
            K::RenewLiveView => (General, Some(Read), false),
            K::CloseLiveView => (General, Some(Read), false),
            K::LiveViewStatus => (General, Some(Read), false),
            K::LiveViewControl => (General, Some(Instruction), true),
            // A pause lifted by hand (`runtime-client` 36): a general instruction recorded through
            // G14.
            K::LiftTaskPause => (General, Some(Instruction), true),
            // Workflow #285 (`runtime-client` 56): the holds' write, a general instruction recorded
            // through G14, and their read, a general read from memory that records nothing.
            K::LedgerHold => (General, Some(Instruction), true),
            K::LedgerHoldView => (General, Some(Read), false),
            // Workflow #285 (`runtime-client` 58): what was reclaimed of some runs' records, a general
            // read that records nothing.
            K::ReclaimedRuns => (General, Some(Read), false),
        }
    }

    fn row(
        block: InterfaceBlock,
        class: Option<InterfaceClass>,
        g14_copied: bool,
    ) -> InterfaceClassification {
        InterfaceClassification {
            block,
            class,
            g14_copied,
        }
    }

    #[test]
    fn tu1_every_request_kind_has_its_block_class_and_g14_copy() {
        for kind in RuntimeOperationKind::ALL {
            let (block, class, g14_copied) = expected(*kind);
            assert_eq!(
                kind.interface_class(),
                row(block, class, g14_copied),
                "{kind:?}"
            );
        }

        // The new kinds' operations take their kinds' rows.
        for (operation, kind) in [
            (
                RuntimeOperation::BindChannel {
                    channel: RuntimeChannel::Lab,
                    via: Some(ChannelVia::Mcp),
                    initiator: None,
                },
                RuntimeOperationKind::BindChannel,
            ),
            (
                RuntimeOperation::LoadPack {
                    entry: PackLoadEntry::Restore {
                        key: PackRegistryKey::Procedure {
                            package_id: "package.example".to_owned(),
                        },
                    },
                },
                RuntimeOperationKind::LoadPack,
            ),
            (
                RuntimeOperation::UnloadPack {
                    key: PackRegistryKey::StartupPackage {
                        instance_alias: "node.b".to_owned(),
                    },
                    wait_ms: 0,
                },
                RuntimeOperationKind::UnloadPack,
            ),
        ] {
            assert_eq!(operation.kind(), kind);
            let (block, class, g14_copied) = expected(kind);
            assert_eq!(
                operation.interface_class(),
                row(block, class, g14_copied),
                "{kind:?}"
            );
        }
    }

    #[test]
    fn tu1_fact_key_families_are_general_instructions() {
        let offset = priority_offset_fact_key("task.a");
        assert_eq!(fact_key_family(&offset), FactKeyFamily::PriorityOffset);
        assert_eq!(
            fact_key_family(&offset).interface_class(),
            row(General, Some(Instruction), true)
        );
        assert_eq!(
            fact_key_family("display.instance_label"),
            FactKeyFamily::InstanceInformation
        );
        assert_eq!(
            fact_key_family("display.instance_label").interface_class(),
            row(General, Some(Instruction), true)
        );

        let record = FactRecord::priority_offset(
            FactScope::Instance {
                instance_id: "node.b".to_owned(),
            },
            "task.a",
            250,
            1,
            "actingctl.task-offset",
        )
        .expect("priority offset record");
        assert_eq!(
            RuntimeOperation::PublishFact {
                record: record.clone()
            }
            .interface_class(),
            row(General, Some(Instruction), true)
        );
        assert_eq!(
            RuntimeOperation::PublishFacts {
                observation: FactObservation {
                    records: vec![record],
                },
            }
            .interface_class(),
            row(General, Some(Instruction), true)
        );
    }

    #[test]
    fn tu1_host_built_agent_adapter_leases_pass_validate_without_a_channel_judgement() {
        let ids = IdentifierIssuer::new().expect("identifier issuer");
        let token = LeaseToken::new(
            *ids.mint_owner_epoch().expect("owner epoch").transport(),
            *ids.mint_lease_id().expect("lease id").transport(),
            *ids.mint_instance_id().expect("instance id").transport(),
            *ids.mint_holder_id().expect("holder id").transport(),
            100,
        )
        .expect("lease token");
        for operation in [
            RuntimeOperation::acquire_lease("node.b", ids.mint_holder_id().expect("holder id")),
            RuntimeOperation::ReleaseLease { token },
        ] {
            // Option two, which no counter may send once U-6 closes the door ...
            assert_eq!(operation.interface_class().block, Lab(Debugging));
            // ... and the host's own (Agent, Adapter) request still validates.
            let request = RuntimeRequest::new(
                ids.mint_request_id().expect("request id"),
                ids.mint_correlation_id().expect("correlation id"),
                None,
                EventActor::Agent,
                EventSource::Adapter,
                1,
                operation,
            )
            .expect("host-built request");
            assert!(request.validate().is_ok());
        }
    }
}
