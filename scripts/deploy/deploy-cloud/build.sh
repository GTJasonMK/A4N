build_frontend() {
    log_section "构建前端"
    ensure_frontend_dependencies
    # frontend/dist is shared with local app builds; package an isolated snapshot.
    mkdir -p "$CACHE_ROOT"
    local build_dist
    build_dist="$(cd "$CACHE_ROOT" && pwd)/frontend-dist"
    rm -rf -- "$build_dist"
    mkdir -p "$build_dist"
    (
        cd "$FRONTEND_DIR"
        VITE_A4N_BASE_PATH="$PUBLIC_BASE_PATH" \
        VITE_A4N_API_BASE_URL="$API_BASE_URL" \
        VITE_A4N_PACKAGE_SET="$PACKAGE_SET" \
        npm run build -- --outDir "$build_dist"
    )

    [[ -f "$build_dist/index.html" ]] || die "前端构建后未找到 index.html"
    if ! grep -q "$PUBLIC_BASE_PATH/assets/" "$build_dist/index.html"; then
        die "前端资源路径未使用 $PUBLIC_BASE_PATH/assets，请检查 Vite base 配置"
    fi
    FRONTEND_PACKAGE_DIST="$build_dist"
    log_ok "前端部署产物已生成: $build_dist"
}
plan_has_payload() {
    local requested="$1" payload
    for payload in "${PLAN_PAYLOADS[@]}"; do
        [[ "$payload" == "$requested" ]] && return 0
    done
    return 1
}

write_builder_dockerfile() {
    mkdir -p "$CACHE_ROOT"
    cat > "$CACHE_ROOT/Dockerfile.noble-builder" <<DOCKERFILE
FROM $RUST_BASE_IMAGE AS rust
FROM $UBUNTU_BASE_IMAGE
ENV DEBIAN_FRONTEND=noninteractive
ENV RUSTUP_TOOLCHAIN=1.95.0-x86_64-unknown-linux-gnu
ENV PATH=/usr/local/rustup/toolchains/1.95.0-x86_64-unknown-linux-gnu/bin:/usr/local/cargo/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
COPY --from=rust /usr/local/cargo /usr/local/cargo
COPY --from=rust /usr/local/rustup /usr/local/rustup
RUN apt-get clean \\
    && rm -rf /var/lib/apt/lists/* \\
    && apt-get -o Acquire::Retries=3 -o Acquire::http::No-Cache=true update \\
    && apt-get -o Acquire::Retries=3 install -y --no-install-recommends \\
       build-essential pkg-config libssl-dev ca-certificates cmake git curl protobuf-compiler libprotobuf-dev \\
       liblzma-dev zlib1g-dev libbz2-dev libzstd-dev \\
    && rm -rf /var/lib/apt/lists/*
RUN rustc --version \\
    && cargo --version \\
    && protoc --version \\
    && test -f /usr/include/google/protobuf/empty.proto \\
    && getconf GNU_LIBC_VERSION
DOCKERFILE
}

ensure_builder_image() {
    log_section "检查本地构建镜像"
    if $REBUILD_BUILDER || ! docker image inspect "$BUILDER_IMAGE" >/dev/null 2>&1; then
        log_info "构建 Docker 镜像: $BUILDER_IMAGE"
        write_builder_dockerfile
        docker build -t "$BUILDER_IMAGE" - < "$CACHE_ROOT/Dockerfile.noble-builder"
    else
        log_ok "构建镜像已存在: $BUILDER_IMAGE"
    fi

    docker run --rm "$BUILDER_IMAGE" bash -c \
        'rustc --version; cargo --version; protoc --version; getconf GNU_LIBC_VERSION; test -f /usr/include/google/protobuf/empty.proto'
}

build_backend() {
    log_section "本地容器构建后端"
    ensure_builder_image
    mkdir -p "$BUILD_TARGET_DIR" "$BUILD_RELEASE_DIR" "$BUILD_CARGO_HOME/registry" "$BUILD_CARGO_HOME/git"

    local offline_flag=()
    local host_cargo_home="${CARGO_HOME:-$HOME/.cargo}"
    local docker_cache_mounts=(-v "$BUILD_CARGO_HOME:/cargo-home")
    if [[ " ${BUILD_PACKAGES[*]} " == *" a4n-embedding-local-service "* ]]; then
        if [[ "$DEPLOY_MODE" == delta ]]; then
            cmp -s "$A4N_ONNXRUNTIME_ROOT/lib/libonnxruntime.so" "$BUILD_RELEASE_DIR/bin/services/libonnxruntime.so.1" \
                || die "本地 ONNX Runtime 与已部署版本字节不同，请使用 --full"
        fi
        docker_cache_mounts+=(
            -v "$A4N_ONNXRUNTIME_ROOT:/opt/a4n-onnxruntime:ro"
            -e ORT_LIB_PATH=/opt/a4n-onnxruntime/lib
            -e ORT_PREFER_DYNAMIC_LINK=1
            -e LD_LIBRARY_PATH=/opt/a4n-onnxruntime/lib
        )
    fi
    if [[ "$CARGO_OFFLINE" == "true" ]]; then
        [[ -d "$host_cargo_home/registry" ]] || die "离线构建需要 $host_cargo_home/registry，或使用 --online"
        [[ -d "$host_cargo_home/git" ]] || die "离线构建需要 $host_cargo_home/git，或使用 --online"
        offline_flag=(--offline)
        docker_cache_mounts+=(
            -v "$host_cargo_home/registry:/cargo-home/registry:ro"
            -v "$host_cargo_home/git:/cargo-home/git:ro"
        )
        log_info "cargo 使用离线构建"
    else
        log_info "cargo 允许联网构建"
    fi

    local groups group package
    local -a host_args=() worker_args=() optional_worker_args=() core_service_args=() service_args=() import_args=()
    groups="$(release_build_group_rows false "${BUILD_PACKAGES[@]}")"
    while IFS=$'\t' read -r group package; do
        case "$group" in
            host) host_args+=(-p "$package") ;;
            worker) worker_args+=(-p "$package") ;;
            optional-worker) optional_worker_args+=(-p "$package") ;;
            core-service) core_service_args+=(-p "$package") ;;
            service) service_args+=(-p "$package") ;;
            import) import_args+=(-p "$package") ;;
        esac
    done <<<"$groups"
    log_info "Cargo 构建 ${#BUILD_PACKAGES[@]} 个 package，按 Core 和选装能力分组"

    rm -f -- "$DOCKER_BUILD_CIDFILE"
    docker run --rm -t --cidfile "$DOCKER_BUILD_CIDFILE" \
        --user "$(id -u):$(id -g)" \
        -e CARGO_HOME=/cargo-home \
        -e CARGO_TARGET_DIR=/cargo-target \
        -e RUSTUP_HOME=/usr/local/rustup \
        -e CARGO_BUILD_JOBS="${A4N_DEPLOY_CARGO_JOBS:-2}" \
        -e CARGO_TERM_PROGRESS_WHEN=always \
        -e CARGO_TERM_PROGRESS_WIDTH="${A4N_DEPLOY_CARGO_PROGRESS_WIDTH:-100}" \
        -e CARGO_TERM_COLOR=always \
        "${docker_cache_mounts[@]}" \
        -v "$PROJECT_ROOT:/work:ro" \
        -v "$BUILD_TARGET_DIR:/cargo-target" \
        -v "$BUILD_RELEASE_DIR:/cloud-release" \
        -w /work \
        "$BUILDER_IMAGE" \
        bash -euc '
            source scripts/lib/common.sh
            rustc --version
            getconf GNU_LIBC_VERSION
            protoc --version
            common=(cargo build --release --target-dir /cargo-target --locked)
            if [[ -n "$1" ]]; then common+=("$1"); fi
            read -ra packages <<<"$2"
            if (( ${#packages[@]} )); then "${common[@]}" "${packages[@]}"; fi
            for group in "$3" "$4" "$5"; do
                read -ra packages <<<"$group"
                if (( ${#packages[@]} )); then
                    "${common[@]}" --config "$OPTIONAL_COMPONENT_RELEASE_CONFIG" "${packages[@]}"
                    for ((index = 1; index < ${#packages[@]}; index += 2)); do
                        binary=${packages[index]}
                        dependencies="$(readelf -d "/cargo-target/release/$binary")"
                        [[ "$dependencies" != *"[liba4n_db.so]"* && "$dependencies" != *"[libstd-"* ]] \
                            || die "$binary 链接了 Core Rust 运行库"
                    done
                fi
            done
            release=/cloud-release
            export CARGO_ENCODED_RUSTFLAGS="$(runtime_component_encoded_rustflags linux-x86_64 portable)"
            for group in "$6" "$7"; do
                read -ra packages <<<"$group"
                if (( ${#packages[@]} )); then
                    "${common[@]}" --config "profile.release.lto=\"off\"" "${packages[@]}"
                fi
            done
            if [[ -n "$7" ]]; then
                # Later static builds can overwrite the Cargo dylib at the same path.
                mkdir -p "$release/bin/services"
                runtime="$(mktemp -d "$release/.runtime.XXXXXX")"
                trap "rm -rf -- \"\$runtime\"" EXIT
                stdlib=("$(rustc --print target-libdir)"/libstd-*.so)
                (( ${#stdlib[@]} == 1 ))
                copy_release_runtime_library "${stdlib[0]}" "$runtime/${stdlib[0]##*/}" linux
                copy_release_runtime_library /cargo-target/release/deps/liba4n_db.so "$runtime/liba4n_db.so" linux
                rm -f -- "$release/bin/services"/libstd-*.so
                mv "$runtime"/*.so "$release/bin/services/"
            fi
            mkdir -p "$release/bin"
            read -ra paths <<<"$8"
            for path in "${paths[@]}"; do
                install -m 755 "/cargo-target/release/${path#bin/}" "$release/$path.new"
                mv "$release/$path.new" "$release/$path"
            done
        ' bash "${offline_flag[*]}" "${host_args[*]}" "${import_args[*]}" "${service_args[*]}" \
            "${optional_worker_args[*]}" "${core_service_args[*]}" "${worker_args[*]}" "${BUILD_PATHS[*]}" &
    DOCKER_BUILD_PID=$!
    local build_status
    if wait "$DOCKER_BUILD_PID"; then
        build_status=0
    else
        build_status=$?
    fi
    DOCKER_BUILD_PID=""
    ((build_status == 0)) || return "$build_status"
    rm -f -- "$DOCKER_BUILD_CIDFILE"
    DOCKER_BUILD_CIDFILE=""

    local binary
    while IFS= read -r binary; do
        [[ -x "$binary" ]] || die "后端构建后未找到二进制: $binary"
    done < <(required_binary_paths)
    log_ok "所选后端程序构建完成"
}

verify_backend_binaries() {
    log_section "校验后端二进制"
    local binary max_glibc
    while IFS= read -r binary; do
        [[ -x "$binary" ]] || die "后端二进制不存在: $binary"
        file "$binary"
        max_glibc=$(strings "$binary" | grep -E '^GLIBC_[0-9]' | sort -V | tail -1 || true)
        [[ -n "$max_glibc" ]] || die "无法识别二进制 GLIBC 依赖: $binary"
        log_ok "$(basename "$binary") 最高 GLIBC 依赖: $max_glibc"
        if [[ "$(printf '%s\nGLIBC_2.39\n' "$max_glibc" | sort -V | tail -1)" != "GLIBC_2.39" ]]; then
            die "$(basename "$binary") 依赖 $max_glibc，高于线上 Ubuntu 24.04 的 GLIBC_2.39"
        fi
    done < <(required_binary_paths)
}

build_all() {
    [[ "$DEPLOY_MODE" == noop ]] && {
        log_ok "没有新的应用变更，跳过构建"
        return
    }
    if $SKIP_BUILD; then
        log_warn "跳过构建，使用现有产物"
        local binary
        while IFS= read -r binary; do
            [[ -x "$binary" ]] || die "未找到后端二进制: $binary"
        done < <(required_binary_paths)
        return
    fi

    if [[ "$DEPLOY_MODE" == full ]] || plan_has_payload static; then
        build_frontend
    else
        log_info "前端未变化，跳过静态资源构建"
    fi
    if ((${#BUILD_PACKAGES[@]} > 0)); then
        build_backend
    else
        log_info "没有受影响的 Rust package，复用现有二进制"
    fi
}

prepare_package() {
    log_section "制作部署包"
    rm -rf "$PACKAGE_DIR" "$DELTA_DIR" "$PACKAGE_PATH"
    mkdir -p "$PACKAGE_DIR/bin/services"

    local relative
    for relative in "${RELEASE_PATHS[@]}"; do
        cp "$BUILD_RELEASE_DIR/$relative" "$PACKAGE_DIR/$relative"
    done
    local -a stdlib=("$BUILD_RELEASE_DIR/bin/services"/libstd-*.so)
    local db_library="$BUILD_RELEASE_DIR/bin/services/liba4n_db.so"
    [[ ${#stdlib[@]} -eq 1 && -f "${stdlib[0]}" && -f "$db_library" ]] \
        || die "云端构建缓存缺少同批 Core 共享库: $BUILD_RELEASE_DIR/bin/services"
    cp "${stdlib[0]}" "$db_library" "$PACKAGE_DIR/bin/services/"
    if [[ " ${RELEASE_PAYLOADS[*]} " == *" onnxruntime "* ]]; then
        local onnxruntime="$BUILD_RELEASE_DIR/bin/services/libonnxruntime.so.1"
        if [[ "$DEPLOY_MODE" == full ]]; then
            cp -L "$A4N_ONNXRUNTIME_ROOT/lib/libonnxruntime.so" "$onnxruntime"
        fi
        cp "$onnxruntime" "$PACKAGE_DIR/bin/services/"
    fi
    if [[ " ${RELEASE_PAYLOADS[*]} " == *" external-binaries "* ]]; then
        local names name
        names="$(release_external_binary_names "$PACKAGE_SET" "$TARGET_PLATFORM")"
        while IFS= read -r name; do
            if [[ "$DEPLOY_MODE" == full ]]; then
                "$PROJECT_ROOT/scripts/dev/setup-$name.sh" --target "$TARGET_PLATFORM" --output "$BUILD_RELEASE_DIR/bin/services/$name" --release
                install -Dm644 "$PROJECT_ROOT/tools/$name/LICENSE" "$PACKAGE_DIR/licenses/$name.txt"
            fi
            cp "$BUILD_RELEASE_DIR/bin/services/$name" "$PACKAGE_DIR/bin/services/"
        done <<<"$names"
    fi
    if plan_has_payload static; then
        [[ -f "$FRONTEND_PACKAGE_DIST/index.html" ]] \
            || die "未找到前端部署产物: $FRONTEND_PACKAGE_DIST"
        cp -a "$FRONTEND_PACKAGE_DIST/." "$PACKAGE_DIR/static/"
        cmp -s "$FRONTEND_PACKAGE_DIST/index.html" "$PACKAGE_DIR/static/index.html" \
            || die "部署包中的 static/index.html 与前端部署产物不一致"
        local packaged_asset_path
        packaged_asset_path="$(grep -m1 -oE 'src=\"[^\"]+\.js\"' "$PACKAGE_DIR/static/index.html" \
            | sed -n 's/^src=\"\([^\"]*\)\"$/\1/p')"
        [[ "$packaged_asset_path" == "$PUBLIC_BASE_PATH/assets/"* ]] \
            || die "部署包 JS asset 路径不是 $PUBLIC_BASE_PATH/assets: ${packaged_asset_path:-<missing>}"
    fi
    if plan_has_payload prompts; then
        [[ -f "$PROMPTS_DIR/_registry.yaml" ]] || die "提示词能力缺少 prompts/_registry.yaml"
        mkdir -p "$PACKAGE_DIR/prompts"
        cp -a "$PROMPTS_DIR/." "$PACKAGE_DIR/prompts/"
    fi
    find "$PACKAGE_DIR/bin" -type f -exec chmod 755 {} +

    ruby "$RELEASE_MANIFEST_TOOL" generate \
        --package-root "$PACKAGE_DIR" \
        --target "$TARGET_PLATFORM" \
        --package "$HOST_PACKAGE" \
        --package-set "$PACKAGE_SET" \
        --runtime-files "${stdlib[0]##*/},liba4n_db.so" \
        --output "$PACKAGE_DIR/release-manifest.json"
    ruby "$RELEASE_MANIFEST_TOOL" verify \
        --package-root "$PACKAGE_DIR" \
        --package-set "$PACKAGE_SET" \
        --manifest "$PACKAGE_DIR/release-manifest.json"
    (cd "$PACKAGE_DIR" && sha256sum -c release-manifest.sha256 >/dev/null)
    RELEASE_ID="$(sha256sum "$PACKAGE_DIR/release-manifest.json" | cut -d' ' -f1)"

    if [[ "$DEPLOY_MODE" == delta ]]; then
        mkdir -p "$DELTA_DIR"
        ruby "$DEPLOY_PLAN_TOOL" delta \
            --plan "$DEPLOY_PLAN_PATH" \
            --state "$REMOTE_STATE_CACHE" \
            --manifest "$PACKAGE_DIR/release-manifest.json" \
            --output "$DELTA_MANIFEST_PATH"
        local paths
        local -a delta_files=()
        paths="$(ruby -rjson -e 'puts JSON.parse(File.read(ARGV.fetch(0))).fetch("files").map { |entry| entry.fetch("path") }' "$DELTA_MANIFEST_PATH")"
        if [[ -n "$paths" ]]; then
            mapfile -t delta_files <<<"$paths"
        fi
        tar -czf "$PACKAGE_PATH" -C "$DELTA_DIR" delta-manifest.json -C "$PACKAGE_DIR" \
            release-manifest.json release-manifest.sha256 "${delta_files[@]}"
    else
        tar -C "$PACKAGE_DIR" -czf "$PACKAGE_PATH" .
    fi
    sha256sum "$PACKAGE_PATH" > "$PACKAGE_PATH.sha256"
    PACKAGE_SHA256="$(cut -d' ' -f1 "$PACKAGE_PATH.sha256")"
    PACKAGE_CREATED_AT="$(date --iso-8601=seconds)"
    PACKAGE_SIZE="$(du -h "$PACKAGE_PATH" | cut -f1)"

    log_ok "部署包: $PACKAGE_PATH"
    log_ok "SHA256: $PACKAGE_SHA256"
    log_ok "部署模式: $DEPLOY_MODE"
    log_ok "发布清单包含 ${#RELEASE_PATHS[@]} 个程序"
    du -sh "$PACKAGE_PATH"
}

remote_shell_quote() {
    local value="$1"
    printf "'%s'" "${value//\'/\'\\\'\'}"
}

upload_package() {
    log_section "上传部署包"

    local remote_partial="${REMOTE_PACKAGE}.part"
    local remote_partial_arg
    local remote_package_arg
    local local_sum
    local remote_sum
    local rsync_ssh
    local remote_rsync=false
    local ssh_status
    local probe_attempt
    local upload_attempt
    remote_partial_arg="$(remote_shell_quote "$remote_partial")"
    remote_package_arg="$(remote_shell_quote "$REMOTE_PACKAGE")"
    local_sum="$(cut -d' ' -f1 "$PACKAGE_PATH.sha256")"

    log_info "上传大小: ${PACKAGE_SIZE:-$(du -h "$PACKAGE_PATH" | cut -f1)}"
    if command -v rsync >/dev/null 2>&1; then
        for probe_attempt in 1 2 3; do
            if ssh "${SSH_OPTS[@]}" "$REMOTE" "command -v rsync >/dev/null 2>&1 || exit 42"; then
                remote_rsync=true
                break
            else
                ssh_status=$?
            fi
            [[ "$ssh_status" == 42 ]] && break
            if ((probe_attempt == 3)); then
                die "SSH 检查远端 rsync 失败（退出码 $ssh_status），停止上传"
            fi
            log_warn "SSH 检查远端 rsync 失败（退出码 $ssh_status），5 秒后重试 $probe_attempt/3"
            sleep 5
        done
    fi

    if [[ "$remote_rsync" == true ]]; then
        printf -v rsync_ssh '%q ' ssh "${SSH_OPTS[@]}"
        ssh "${SSH_OPTS[@]}" "$REMOTE" \
            "if [[ ! -e $remote_partial_arg && -f $remote_package_arg ]]; then cp -a -- $remote_package_arg $remote_partial_arg; fi"
        log_info "上传方式: rsync（复用上次部署包，支持断点续传；下面显示实时进度）"
        for upload_attempt in 1 2 3; do
            if rsync \
                --human-readable \
                --info=progress2 \
                --partial \
                --rsh="$rsync_ssh" \
                "$PACKAGE_PATH" "$REMOTE:$remote_partial"; then
                break
            else
                ssh_status=$?
            fi
            if ((upload_attempt == 3)); then
                return "$ssh_status"
            fi
            log_warn "rsync 上传中断（退出码 $ssh_status），5 秒后重试 $upload_attempt/3"
            sleep 5
        done
    else
        log_info "上传方式: SSH 流式传输（下面显示已传输字节数）"
        dd if="$PACKAGE_PATH" bs=4M status=progress \
            | ssh "${SSH_OPTS[@]}" "$REMOTE" "cat > $remote_partial_arg"
    fi

    remote_sum="$(ssh "${SSH_OPTS[@]}" "$REMOTE" "sha256sum $remote_partial_arg | cut -d' ' -f1")"
    if [[ "$local_sum" != "$remote_sum" ]]; then
        die "上传包校验和不一致，临时文件已保留以便继续上传: $remote_partial"
    fi
    ssh "${SSH_OPTS[@]}" "$REMOTE" "mv -f -- $remote_partial_arg $remote_package_arg"
    log_ok "上传完成并通过 SHA256 校验"
}
