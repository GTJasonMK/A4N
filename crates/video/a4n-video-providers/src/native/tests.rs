use super::*;

fn request() -> VideoGenerationRequest {
    VideoGenerationRequest {
        prompt: "test".into(),
        negative_prompt: None,
        model: "wan2.7-i2v-2026-04-25".into(),
        width: 1280,
        height: 720,
        fps: 24,
        duration_secs: 8,
        media: VideoMediaInput::Frames {
            first: "https://example.invalid/first.png".into(),
            last: None,
            references: Vec::new(),
        },
    }
}

#[test]
fn wan_27_images_use_media_and_do_not_send_text_video_ratio() {
    let body = dashscope_request_body(&request()).unwrap();
    assert_eq!(body["input"]["media"][0]["type"], "first_frame");
    assert_eq!(
        body["input"]["media"][0]["url"],
        "https://example.invalid/first.png"
    );
    assert!(body["input"].get("img_url").is_none());
    assert!(body["parameters"].get("ratio").is_none());
}

#[test]
fn ark_frames_keep_the_input_ratio() {
    let body = ark_request_body(&request()).unwrap();
    assert_eq!(body["ratio"], "adaptive");
}

#[test]
fn seedance_one_does_not_receive_unsupported_audio_parameters() {
    let mut input = request();
    input.model = "doubao-seedance-1-0-pro-250528".into();
    assert!(
        ark_request_body(&input)
            .unwrap()
            .get("generate_audio")
            .is_none()
    );
    input.model = "doubao-seedance-2-5-260628".into();
    assert_eq!(ark_request_body(&input).unwrap()["generate_audio"], true);
}

#[test]
fn vertex_pending_operations_may_omit_done() {
    let value = json!({"name":"projects/p/locations/l/publishers/google/models/veo-3.1-generate-001/operations/job"});
    assert!(matches!(
        NativeVideoProtocol::Vertex.status(&value),
        Some(JobStatus::Running)
    ));
    let invalid = json!({"name": value["name"], "done": "yes"});
    assert!(NativeVideoProtocol::Vertex.status(&invalid).is_none());
}

#[test]
fn task_and_model_path_segments_cannot_change_request_paths() {
    for value in [
        "veo-3.1-generate-001",
        "job_1",
        "123e4567-e89b-12d3-a456-426614174000",
    ] {
        validate_path_segment(value).unwrap();
    }
    for value in [
        "",
        ".",
        "..",
        "../jobs",
        "a/b",
        "a?key=value",
        "a%2fb",
        "a#b",
    ] {
        assert!(validate_path_segment(value).is_err(), "accepted {value}");
    }
}

#[test]
fn native_failure_reasons_are_preserved() {
    let ark = json!({"status":"failed","error":{"code":"Rejected","message":"specific Ark error"}});
    assert!(
        matches!(NativeVideoProtocol::Ark.status(&ark), Some(JobStatus::Failed(message)) if message.contains("specific Ark error"))
    );
    let wan =
        json!({"output":{"task_status":"FAILED","code":"Rejected","message":"specific Wan error"}});
    assert!(
        matches!(NativeVideoProtocol::Dashscope.status(&wan), Some(JobStatus::Failed(message)) if message.contains("specific Wan error"))
    );
}
