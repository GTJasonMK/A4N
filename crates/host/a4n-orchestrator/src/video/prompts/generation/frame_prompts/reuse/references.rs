use std::collections::{HashMap, HashSet};

use crate::video::prompts::json::{VideoFramePrompt, VideoSegmentPlan};
use crate::video::prompts::store::PromptWorkflowMode;

use super::super::VideoUnitPlan;

pub(in crate::video::prompts::generation::frame_prompts) fn video_prompt_unit_segments_with_reference_ids(
    workflow_mode: PromptWorkflowMode,
    units: &[VideoUnitPlan],
    frame_by_number: &HashMap<i32, VideoFramePrompt>,
    frame_image_ids_by_number: &HashMap<i32, i64>,
    generation_reference_ids: &[i64],
) -> Vec<VideoSegmentPlan> {
    units
        .iter()
        .map(|unit| {
            let mut segment = unit.prompt_segment.clone();
            segment.reference_image_ids = video_prompt_reference_ids_for_unit(
                workflow_mode,
                unit,
                frame_by_number,
                frame_image_ids_by_number,
                generation_reference_ids,
            );
            segment
        })
        .collect()
}

pub(in crate::video::prompts::generation::frame_prompts) fn video_prompt_reference_ids_for_unit(
    workflow_mode: PromptWorkflowMode,
    unit: &VideoUnitPlan,
    frame_by_number: &HashMap<i32, VideoFramePrompt>,
    frame_image_ids_by_number: &HashMap<i32, i64>,
    generation_reference_ids: &[i64],
) -> Vec<i64> {
    let mut refs = Vec::new();
    let mut seen = HashSet::new();
    match workflow_mode {
        PromptWorkflowMode::SharedSegmentPlan => {
            unreachable!("共享片段规划不参与卡片媒体引用计算")
        }
        PromptWorkflowMode::BoundaryFrames | PromptWorkflowMode::ChatVideo => {
            for frame_number in [unit.start_frame_number, unit.end_frame_number]
                .into_iter()
                .flatten()
            {
                if let Some(image_id) = frame_image_ids_by_number.get(&frame_number) {
                    extend_unique_reference_ids_with_seen(&mut refs, &mut seen, &[*image_id]);
                }
                if let Some(frame) = frame_by_number.get(&frame_number) {
                    extend_unique_reference_ids_with_seen(
                        &mut refs,
                        &mut seen,
                        &frame.reference_image_ids,
                    );
                }
            }
        }
        PromptWorkflowMode::FirstFrameChain => {
            if let Some(number) = unit.start_frame_number {
                if let Some(image_id) = frame_image_ids_by_number.get(&number) {
                    extend_unique_reference_ids_with_seen(&mut refs, &mut seen, &[*image_id]);
                }
                if let Some(frame) = frame_by_number.get(&number) {
                    extend_unique_reference_ids_with_seen(
                        &mut refs,
                        &mut seen,
                        &frame.reference_image_ids,
                    );
                }
            }
        }
        PromptWorkflowMode::Storyboard => {
            if let Some(storyboard_number) = unit.storyboard_number {
                if let Some(image_id) = frame_image_ids_by_number.get(&storyboard_number) {
                    extend_unique_reference_ids_with_seen(&mut refs, &mut seen, &[*image_id]);
                }
                if let Some(frame) = frame_by_number.get(&storyboard_number) {
                    extend_unique_reference_ids_with_seen(
                        &mut refs,
                        &mut seen,
                        &frame.reference_image_ids,
                    );
                }
            }
        }
    }
    extend_unique_reference_ids_with_seen(&mut refs, &mut seen, generation_reference_ids);
    refs
}

fn extend_unique_reference_ids_with_seen(
    target: &mut Vec<i64>,
    seen: &mut HashSet<i64>,
    source: &[i64],
) {
    for image_id in source {
        if *image_id > 0 && seen.insert(*image_id) {
            target.push(*image_id);
        }
    }
}

pub(in crate::video::prompts::generation::frame_prompts) fn video_prompt_workflow_reference_ids(
    segments: &[VideoSegmentPlan],
) -> Vec<i64> {
    let mut refs = Vec::new();
    let mut seen = HashSet::new();
    for segment in segments {
        extend_unique_reference_ids_with_seen(&mut refs, &mut seen, &segment.reference_image_ids);
    }
    refs
}
