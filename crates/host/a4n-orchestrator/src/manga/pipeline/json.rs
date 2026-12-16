use a4n_domain::manga::model_output::MANGA_PIPELINE_PROMPTS;
#[cfg(test)]
#[test]
fn model_contract_matrix() {
    for prompt in MANGA_PIPELINE_PROMPTS {
        a4n_test_support::model_contract::emit_schema(prompt.name, prompt.output_schema());
    }
}
