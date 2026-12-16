---
name: director_point_image
---
<!-- a4n:definition {"schema_version":1,"task":"director","stage":"point_image","request_kind":"image","regions":[],"messages":[{"id":"prompt","role":"user","source":{"kind":"regions","region_ids":["goal","method","reference","style"]}}],"parameters":{},"output_contract":null} -->

<!-- a4n:region {"id":"goal","title":"画面目标","kind":"goal","enabled":true} -->
为指定图片点生成一张完整分镜图片。

<!-- a4n:region {"id":"method","title":"画面组织","kind":"method","enabled":true} -->
依据当前点的静态画面描述、所属镜头段与场景资料确定主体、动作瞬间、景别、空间位置、视线与光线。用户描述用于调整本次画面；参考图用于保持已指定主体与画面特征。镜头段的变化只用于理解当前瞬间，不将前后多个时刻拼成多格。

<!-- a4n:region {"id":"reference","title":"参考资料","kind":"reference","enabled":true} -->
{{ context_json }}

<!-- a4n:region {"id":"style","title":"画面约束","kind":"style","enabled":true} -->
遵循指定画幅。不要画时间条、字幕、标注或编辑器界面。
