---
name: chapter_shooting_design_unit
---
<!-- a4n:definition {"schema_version":1,"task":"shooting_script","stage":"shot_design","regions":[],"messages":[{"id":"instructions","role":"system","source":{"kind":"regions","region_ids":["goal","method","reference","output"]}},{"id":"input","role":"user","source":{"kind":"input"}}],"parameters":{}} -->

<!-- a4n:region {"id":"goal","title":"目标镜头","kind":"goal","enabled":true} -->
为 target_shot 指定的唯一镜头设计可执行的画面、表演、声音与首尾状态，让已确认导演意图和必须呈现的事实成为可见、可听的内容。

<!-- a4n:region {"id":"method","title":"拍摄设计方法","kind":"method","enabled":true} -->
1. 先确定镜头需要让观众观察到的动作、信息和关系变化，再选择与之相符的景别、角度、焦点、构图和摄影运动。
2. 以角色起点、移动和终点组织 blocking。检查场景主轴、屏幕方向、视线、人物位置、持有物、动作相位、光线和环境声能否接续。
3. 将 required_performance_facts 落到 required=true 的表演节拍，按动作顺序体现目标、阻碍、可见行动和反应。多人行动拆成独立 actor，dialogue cue 绑定本镜头真实 beat_id。
4. 以进入和结束状态兑现转场合同要求的动作、声音、观众认知与切点。明确导演要求的跳跃或歧义，不用意外错位制造它。
5. 声音分别处理对白、环境、拟音、音乐和静音。只描述节拍顺序和状态变化，时间与时长使用权威导演编排，不自行估算秒数。

<!-- a4n:region {"id":"reference","title":"锁定方案与证据","kind":"reference","enabled":true} -->
原样保留已校验叙事单元的身份、编排、人物、戏剧目标与转场。shots 只包含 target_shot.segment_id 对应的一项，不增删、合并或调序。正文和 director:{segment_id} 来源须实际支持所属镜头，不能借用相邻单元。actor 为 null 或 participants 中的单一项。下一镜头图片默认是本镜头结束接点，只有明确 end_frame 时才使用该专属尾帧。

<!-- a4n:region {"id":"output","title":"拍摄设计输出","kind":"output","enabled":true} -->
严格使用当前 ShootingSceneV2、ShootingShotV2 及表演节拍的输出定义，完整保留对象、数组、枚举与可空字段类型。viewpoint 和 spatial_continuity 为对象；shots 只有目标镜头一项；声音轨道是数组，转场 preserved_sound 是单个字符串或 null。应用维护显示序号、稳定 beat ID、权威时间、图片和画幅。只返回完整结果，不附另一套结构示例或解释。
