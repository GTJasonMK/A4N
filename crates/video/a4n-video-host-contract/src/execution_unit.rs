use a4n_error::AppError;
use a4n_video_contract::{
    VIDEO_EXECUTION_UNIT_V2, VideoContentUnitV2, VideoExecutionUnitKindV2, VideoExecutionUnitV2,
    VideoSegmentPlanV2,
};

pub fn content_video_unit(
    segment: &VideoSegmentPlanV2,
    duration_secs: i32,
    unit_number: i32,
) -> Result<VideoExecutionUnitV2, AppError> {
    let end_frame = unit_number
        .checked_add(1)
        .ok_or_else(|| AppError::InvalidArgument("目标片段编号超过边界帧可表示范围".into()))?;
    let mut prompt_segment = segment.clone();
    prompt_segment.segment_number = unit_number;
    retime_segment_for_execution(&mut prompt_segment, duration_secs)?;
    prompt_segment.transition_to_next = None;
    let end_frame_number = if segment
        .director_constraints
        .as_ref()
        .is_some_and(|director| director.end_frame.is_none())
    {
        None
    } else {
        Some(end_frame)
    };
    Ok(VideoExecutionUnitV2 {
        schema_version: VIDEO_EXECUTION_UNIT_V2.to_string(),
        unit_number,
        duration_secs,
        start_frame_number: Some(unit_number),
        end_frame_number,
        storyboard_number: Some(unit_number),
        kind: VideoExecutionUnitKindV2::Content(VideoContentUnitV2 {
            source_segment_number: segment.segment_number,
        }),
        prompt_segment,
    })
}

fn retime_segment_for_execution(
    segment: &mut VideoSegmentPlanV2,
    duration_secs: i32,
) -> Result<(), AppError> {
    if !(1..=60).contains(&duration_secs) {
        return Err(AppError::InvalidArgument(
            "视频生成时长必须在 1 到 60 秒之间".into(),
        ));
    }
    // 仅伸缩执行副本中的时间，保留共享规划及导演编排的内容身份。
    if let Some(director) = &mut segment.director_constraints {
        let source_ms = u64::try_from(
            director
                .video_duration_secs()
                .map_err(AppError::InvalidArgument)?,
        )
        .map_err(|_| AppError::InvalidArgument("导演镜头时长无效".into()))?
            * 1000;
        let target_ms = duration_secs as u64 * 1000;
        if source_ms != target_ms {
            for point in director
                .keyframes
                .iter_mut()
                .chain(director.end_frame.iter_mut())
            {
                point.at_ms = ((u128::from(point.at_ms) * u128::from(target_ms)
                    + u128::from(source_ms / 2))
                    / u128::from(source_ms)) as u64;
            }
            director.start_ms = 0;
            director.end_ms = target_ms;
        }
    }
    segment.duration_secs = duration_secs;
    let blocks = &mut segment.performance_plan.time_blocks;
    if blocks.is_empty() {
        return Ok(());
    }
    let source_end_sec = blocks
        .last()
        .map(|block| block.end_sec)
        .filter(|value| value.is_finite() && *value > 0.0)
        .ok_or_else(|| {
            AppError::InvalidArgument(format!(
                "视频单元 #{} 无法从 performance_plan.time_blocks 推导原始时长",
                segment.segment_number
            ))
        })?;
    let scale = f64::from(duration_secs) / source_end_sec;
    let last_index = blocks.len() - 1;
    let mut next_start_sec = 0.0;
    for (index, block) in blocks.iter_mut().enumerate() {
        let source_end = block.end_sec;
        if !source_end.is_finite() {
            return Err(AppError::InvalidArgument(format!(
                "视频单元 #{} time_blocks[{}].end_sec 必须是有限数字",
                segment.segment_number,
                index + 1
            )));
        }
        let end_sec = if index == last_index {
            f64::from(duration_secs)
        } else {
            (source_end * scale * 100.0).round() / 100.0
        };
        if end_sec <= next_start_sec {
            return Err(AppError::InvalidArgument(format!(
                "视频单元 #{} time_blocks[{}].end_sec 重定时后必须大于 start_sec",
                segment.segment_number,
                index + 1
            )));
        }
        block.start_sec = next_start_sec;
        block.end_sec = end_sec;
        next_start_sec = end_sec;
    }
    Ok(())
}
