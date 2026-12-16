use a4n_domain::manga::MangaPreprocessingStep;
use a4n_manga_core::pipeline::output_schema;
#[cfg(test)]
#[test]
fn model_contract_matrix() {
    for name in MangaPreprocessingStep::ALL
        .map(|step| step.prompt_name())
        .into_iter()
        .chain([
            "manga_page_outline",
            "manga_page_content",
            "manga_page_adaptation_plan",
            "manga_page_storyboard",
            "manga_page_reference_discovery",
            "manga_page_drawing_prompt",
        ])
    {
        a4n_test_support::model_contract::emit_schema(name, output_schema(name).unwrap());
    }
}
