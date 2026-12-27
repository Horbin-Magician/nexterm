//! Isolated local echo fixture for tests/quality.py. Run only as a
//! short-lived client of Nexterm's disposable native pseudo-terminal.
use std::io::{self, Read, Write};

#[cfg(windows)]
fn raw() -> io::Result<()> {
    use windows_sys::Win32::System::Console::{
        ENABLE_ECHO_INPUT, ENABLE_LINE_INPUT, GetConsoleMode, GetStdHandle, STD_INPUT_HANDLE,
        SetConsoleMode,
    };
    let mut mode = 0;
    // SAFETY: query and configure this test child's own console input.
    // Neither the borrowed handle nor a pointer is retained.
    unsafe {
        let input = GetStdHandle(STD_INPUT_HANDLE);
        if GetConsoleMode(input, &mut mode) == 0
            || SetConsoleMode(input, mode & !(ENABLE_ECHO_INPUT | ENABLE_LINE_INPUT)) == 0
        {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

#[cfg(unix)]
fn raw() -> io::Result<()> {
    let status = std::process::Command::new("/bin/stty")
        .args(["raw", "-echo"])
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other("stty failed"))
    }
}

fn main() -> io::Result<()> {
    if std::env::var("TERM_PROGRAM").as_deref() != Ok("Nexterm")
        || std::env::var("NEXTERM_ECHO_FIXTURE").as_deref() != Ok("1")
    {
        return Err(io::Error::other("use tests/quality.py to start this probe"));
    }
    raw()?;
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    write!(output, "probe-ready\r\n")?;
    output.flush()?;
    let mut key = [0u8; 1];
    for n in 0..100 {
        input.read_exact(&mut key)?;
        if key[0] != b'x' {
            return Err(io::Error::other("unexpected input"));
        }
        write!(output, "local-{n:03}=x\r\n")?;
        output.flush()?;
    }
    input.read_exact(&mut key)?;
    Ok(())
}
