fn main() {
    println!("cargo:rerun-if-changed=assets/app.ico");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/app.ico");
        res.set("ProductName", "WinYtdlp");
        res.set(
            "FileDescription",
            "WinYtdlp - Modern Windows yt-dlp Desktop & CLI Client",
        );
        res.set("OriginalFilename", "win-ytdlp.exe");
        res.set("InternalName", "win-ytdlp");
        res.set(
            "LegalCopyright",
            "Copyright (c) 2026 WinYtdlp Contributors (MIT License)",
        );
        res.compile().expect("failed to compile Windows PE resources");
    }
}
