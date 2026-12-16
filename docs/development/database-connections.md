# 数据库连接预算

[开发与测试](README.md)

本地完整实例包含 30 个数据库 worker 和一个 Host，PostgreSQL 默认只允许 100 个连接。所有业务进程通过 `a4n-db-session::DbHandle` 建池，每池最多 2 个连接，最少 1 个；Host 的 generation owner 锁单独使用 1 个连接。当前业务连接池总上限为 62，加 owner 锁为 63，给迁移、诊断及短期维护连接保留余量。增加 worker 或额外业务连接池时，须重新核对总预算。

`DbHandle::connect_default` 和漫画 worker 的建池入口共用同一实现，不得恢复依赖库的默认池大小或另设独立上限。超出池容量的请求等待空闲连接，等待失败仍明确报错，不重发业务写入。

`list_profiles` 的一次历史故障中，数据库同时记录了 `too many clients already`。隔离复现使用 31 个进程池、248 个并发查询，旧实现占用 98 个连接，约 5 秒后出现 `ConnectionAcquire(Timeout)`。该错误发生在获取连接阶段，不能据此认定角色 SQL 执行了 5 秒。

`run_with_test_database.py` 为每次隔离运行生成一次性提供商凭据加密密钥，传给测试及其子进程；密钥不写入报告，也不复用用户的配置密钥。

通用数据库测试和小说评测的隔离 PostgreSQL 使用镜像默认连接上限，不再提高到 300。连接池回归须在专用 PostgreSQL 实例中执行，避免并发压力影响用户数据库：

```bash
flock /home/fufu/Code/A4N/work/.debug-build.lock bash -c '
  set -e
  export CARGO_TARGET_DIR=/home/fufu/Code/A4N/work/debug/target
  cargo test -p a4n-db --test connection_budget --no-run
  python3 scripts/tests/run_with_test_database.py --timeout 60 -- \
    timeout 60s cargo test -p a4n-db --test connection_budget -- --test-threads=1 --nocapture
'
```

该测试从进程目录读取 worker 数量，覆盖普通、默认和漫画三个建池入口，验证并发查询全部完成、实际连接占用不超过预算，以及负载结束后连接池仍可使用。完整 CLI/Server 回归还需在默认 100 连接的隔离实例上运行。
