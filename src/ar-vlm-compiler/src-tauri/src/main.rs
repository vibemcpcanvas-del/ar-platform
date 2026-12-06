fn main() {
    let arguments: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    if arguments
        .first()
        .is_some_and(|argument| argument == "--cli")
    {
        if let Err(error) = ar_vlm_compiler_lib::run_cli(&arguments[1..]) {
            eprintln!("ar-vlm-compiler: {error:#}");
            std::process::exit(2);
        }
        return;
    }

    #[cfg(windows)]
    unsafe {
        let _ = windows::Win32::System::Console::FreeConsole();
    }

    ar_vlm_compiler_lib::run();
}
