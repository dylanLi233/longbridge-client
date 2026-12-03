fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Official schemas from longportapp/openapi-protobufs at c3c1a3e1dbc08155d150d0a6ee549f2f391de5fb.
    // gateway.proto: 桌面端私有 lb.quote.gateway.KlineResponse（REST /v3/quote/kline 响应）
    let files = [
        "proto/control/control.proto",
        "proto/quote/api.proto",
        "proto/gateway/gateway.proto",
    ];
    for file in files {
        println!("cargo:rerun-if-changed={file}");
    }
    prost_build::Config::new().compile_fds(protox::compile(files, ["proto"])?)?;
    Ok(())
}
