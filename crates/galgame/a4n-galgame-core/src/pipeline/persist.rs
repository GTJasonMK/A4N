mod branches;
mod contracts;
mod plan;
mod rules;
mod sources;
mod validation;
mod visual;

pub use contracts::{
    GalgameAdaptationSceneRef, GalgamePersistChoice, GalgamePersistLine, GalgamePersistScene,
    GalgameScriptPersistPlan,
};
pub use plan::build_galgame_script_persist_plan;
pub use validation::validate_galgame_branch_design;
pub use validation::{validate_galgame_script_adaptation, validate_galgame_staging};

#[cfg(test)]
mod tests;
