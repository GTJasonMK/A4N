use a4n_domain::manga::{
    MangaPageGenerationLayoutV3, MangaPageGenerationLayoutV4, MangaPagePromptRecord,
};

pub(crate) fn manga_page_generation_layout(
    prompt: &MangaPagePromptRecord,
) -> Result<MangaPageGenerationLayoutV3, String> {
    a4n_manga_core::manga_page_generation_layout(
        prompt.id,
        prompt.page_number,
        prompt.layout.as_ref(),
    )
}

pub(crate) fn manga_page_pipeline_layout(
    prompt: &MangaPagePromptRecord,
) -> Result<MangaPageGenerationLayoutV4, String> {
    a4n_manga_core::manga_page_pipeline_layout(
        prompt.id,
        prompt.page_number,
        prompt.layout.as_ref(),
    )
}
