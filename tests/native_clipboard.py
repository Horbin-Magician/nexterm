"""Exercise a disposable OS clipboard with a local, non-executing SSH fixture."""
import os
from pathlib import Path
import subprocess
import sys
import time

import window_check


def exercise(window, wait, events):
    if not window_check.hosted() or sys.platform not in ("win32", "darwin"):
        raise RuntimeError("clipboard tests require a disposable hosted desktop")
    sample = "echo 粘贴内容"
    expected = "reply=粘贴内容"
    if sys.platform == "win32":
        shell = Path(os.environ["SystemRoot"]) / "System32/WindowsPowerShell/v1.0/powershell.exe"

        def run(statement):
            # Only fixed test inputs are sent to the helper. Clipboard data
            # never goes into a command line, a script, or a failure report.
            script = ("$ErrorActionPreference='Stop'\nAdd-Type -AssemblyName System.Windows.Forms\n"
                      "$clip=[System.Windows.Forms.Clipboard]\n" + statement)
            return subprocess.check_output(
                [shell, "-WindowStyle", "Hidden", "-NoProfile", "-NonInteractive", "-STA", "-Command", script],
                timeout=20,
            )

        def put(text):
            if text:
                run("$clip::SetText('echo 粘贴内容')")
            else:
                run("$clip::Clear()")

        def read():
            return run("$bytes=[Text.Encoding]::UTF8.GetBytes($clip::GetText())\n"
                       "[Console]::OpenStandardOutput().Write($bytes,0,$bytes.Length)")
    else:
        env = {**os.environ, "LANG": "en_US.UTF-8", "LC_ALL": "en_US.UTF-8"}

        def put(text):
            subprocess.run(["/usr/bin/pbcopy"], input=text.encode(), env=env, check=True, timeout=10)

        def read():
            return subprocess.check_output(["/usr/bin/pbpaste"], env=env, timeout=10)

    # Do not inspect the previous clipboard. The disposable desktop is owned
    # by this job. Reset it again on completion, including on a failed check.
    try:
        put(sample)
        if read() != sample.encode():
            raise RuntimeError("clipboard fixture not ready")
        window.clipboard("paste")
        time.sleep(.6)
        if "paste-once" in events():
            raise AssertionError("single-line paste executed without Enter")
        window.key("enter")
        wait("Pasted CJK command delivered", lambda: "paste-once" in events())
        time.sleep(.6)
        window.clipboard("all")
        window.clipboard("copy")
        time.sleep(.75)
        result = read()
        if b"reply=m1-only-once" not in result or result.count(expected.encode()) != 1 or b"\x1b" in result:
            raise AssertionError("clipboard copy lost output, duplicated it, or exposed styling")
        if events().count("paste-once") != 1:
            raise AssertionError("unexpected number of pasted commands")
        print("PASS native clipboard: UTF-8 paste, manual Enter, exact echo, plain text copy", flush=True)
    finally:
        put("")
