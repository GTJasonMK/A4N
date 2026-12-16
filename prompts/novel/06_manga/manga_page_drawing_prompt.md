---
name: manga_page_drawing_prompt
---
<!-- a4n:definition {"schema_version":1,"task":"manga","stage":"drawing_prompt","regions":[],"messages":[{"id":"instructions","role":"system","source":{"kind":"regions","region_ids":["goal","method","reference","output"]}},{"id":"input","role":"user","source":{"kind":"input"}}],"parameters":{}} -->

<!-- a4n:region {"id":"goal","title":"整页绘图目标","kind":"goal","enabled":true} -->
将已经校验的完整漫画页转述成可直接交给图像模型的中文提示词，忠实实现画格合同。

<!-- a4n:region {"id":"method","title":"绘图描述方法","kind":"method","enabled":true} -->
按 reading_flow 和 panel_number 顺序逐格描述功能、尺寸、景别、角度、构图、动作、反应和空间衔接。明确唯一主画格、边框、gutter 与阅读入口出口，保持其他画格各自作用。逐条保留文字层的种类、说话者、原句、位置和避让区域。用具体站位、视线、遮挡、道具、明暗与动作接点表达，不以“电影感”代替布局。

<!-- a4n:region {"id":"reference","title":"页面与参考图","kind":"reference","enabled":true} -->
current_page 是权威画格合同，page_content 和 page_adaptation 补充重点，不得改变格数、次序、人物、动作、文字或边界状态。reference_requirements 是文字视觉约束，不证明存在图片。reference_images 非空时按 slot_label 顺序明确每张图的目标和用途；为空时不编造图片编号。角色外观沿用本页档案及实际参考。

<!-- a4n:region {"id":"output","title":"整页提示词输出","kind":"output","enabled":true} -->
按 manga_page_drawing_prompt_v2 返回对应 page_number 和完整 image_prompt，明确这是完整漫画页。不要合并、拆分或遗漏画格，不重写对白，不附 pages、layout、dialogue_text 或解释。
