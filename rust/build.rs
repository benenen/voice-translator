// cargo 构建脚本
//
// 当前职责：
//   - flutter_rust_bridge codegen 时由 FRB 设置环境变量识别
//   - Android 交叉编译时 cargo-ndk 注入 sysroot
//
// 未来扩展点：
//   - 编译期下载模型 SHA256 列表，写入 OUT_DIR
//   - 自动跑 git rev-parse 写版本号到 env

fn main() {
    println!("cargo:rerun-if-changed=src/api.rs");
    println!("cargo:rerun-if-env-changed=CARGO_CFG_TARGET_OS");

    // FRB v2 在生成 bindings 时会读这个环境变量
    if std::env::var("FRB_CODEGEN").is_ok() {
        println!("cargo:warning=FRB codegen detected");
    }
}
