//! Typed commands owned by the Canvas graph-record worker.

pub use a4n_api_contract::canvas::*;
pub use a4n_canvas_contract::{
    CanvasArtifactResult, CanvasGraphNodeExecutionKind, CanvasGraphPlan, CanvasGraphPlanInput,
    CanvasGraphPreparationApplicationPort, CanvasNodeWorkerPort, CanvasWorkflowPlan,
};
pub use a4n_canvas_contract::{media_node, result_node, text_node};
pub use a4n_worker_contract::{WorkerEnvelope, WorkerResponse};

pub type CanvasImportedMediaRegistration =
    Result<CanvasMediaAssetSummary, a4n_worker_contract::WorkerError>;

pub const CANVAS_RECORD_WORKER_ID: &str = "canvas-record-worker";
pub const CANVAS_RECORD_WORKER_CONTRACT_VERSION: &str = "canvas-records-v13";
pub const CANVAS_GRAPH_READ_CAPABILITY: &str = "canvas.graph.read";
pub const CANVAS_GRAPH_MUTATION_CAPABILITY: &str = "canvas.graph.mutation";
pub const CANVAS_TEXT_EXECUTION_CAPABILITY: &str = "canvas.text.execution";
pub const CANVAS_NODE_PREPARATION_CAPABILITY: &str = "canvas.node.preparation";
pub const CANVAS_MEDIA_PUBLICATION_CAPABILITY: &str = "canvas.media.publication";
pub const CANVAS_GRAPH_GET_OPERATION: &str = "canvas.graph.get";
pub const CANVAS_GRAPH_READ_OPERATION: &str = "canvas.graph.read";
pub const CANVAS_GRAPH_SAVE_OPERATION: &str = "canvas.graph.save";
pub const CANVAS_GRAPH_EDIT_OPERATION: &str = "canvas.graph.edit";
pub const CANVAS_GRAPH_PLAN_OPERATION: &str = "canvas.graph.plan";
pub const CANVAS_NODE_PREPARE_OPERATION: &str = "canvas.node.prepare";
pub const CANVAS_NODE_RESULT_OPERATION: &str = "canvas.node.result";
pub const CANVAS_MEDIA_ARTIFACT_OPERATION: &str = "canvas.media.artifact";
pub const CANVAS_VIDEO_GENERATION_REGISTER_OPERATION: &str = "canvas.video.generation.register";
pub const CANVAS_VIDEO_FILE_PUBLISH_OPERATION: &str = "canvas.video.file.publish";
pub const CANVAS_VIDEO_IMPORT_OPERATION: &str = "canvas.video.import";
pub const CANVAS_VIDEO_ASSEMBLY_BEGIN_OPERATION: &str = "canvas.video.assembly.begin";
pub const CANVAS_VIDEO_FRAME_PREPARE_OPERATION: &str = "canvas.video.frame.prepare";
pub const CANVAS_VIDEO_FRAME_CREATE_OPERATION: &str = "canvas.video.frame.create";
pub const CANVAS_MEDIA_REGISTER_IMPORT_OPERATION: &str = "canvas.media.register_import";
pub const CANVAS_TEXT_PREPARE_OPERATION: &str = "canvas.text.prepare";
pub const CANVAS_TEXT_ARTIFACT_OPERATION: &str = "canvas.text.artifact";
