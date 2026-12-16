use a4n_domain::media::GeneratedVideoRecord;

/// 从视频元数据读取镜头序号。
pub fn video_shot_number(video: &GeneratedVideoRecord) -> Result<i32, String> {
    a4n_video::video_shot_number(video.metadata_json.as_ref(), video.id)
}
