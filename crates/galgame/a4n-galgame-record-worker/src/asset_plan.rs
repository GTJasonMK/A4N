mod collection;
mod contracts;
mod drafts;
mod persistence;
mod planning;
mod reading;

use a4n_api_contract::galgame::{
    GalgameAssetPlan, GalgameAssetPlanItem, GalgameAssetPlanOutcome, GalgameAssetPlanSummary,
};
#[cfg(test)]
mod tests;
