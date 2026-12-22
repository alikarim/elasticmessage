"""Runs a terminal program in a pseudo-terminal, so an interactive agent can be probed without a person."""
import fcntl, os, pty, re, select, signal, struct, termios, threading, time
class Term:
    def __init__(self, argv, cwd):
        env = {k: v for k, v in os.environ.items() if not k.startswith(("CLAUDE", "CODEX_"))}
        env["TERM"] = "xterm-256color"
        self.pid, self.fd = pty.fork()
        if self.pid == 0:
            os.chdir(cwd); os.execvpe(argv[0], argv, env)
        fcntl.ioctl(self.fd, termios.TIOCSWINSZ, struct.pack("HHHH", 50, 160, 0, 0))
        self.raw = b""; self.alive = True
        threading.Thread(target=self._read, daemon=True).start()
    def _read(self):
        while True:
            try: b = os.read(self.fd, 65536)
            except OSError: b = b""
            if not b: self.alive = False; return
            self.raw += b
            # Answer the terminal queries that some programs wait for.
            if b"\x1b[6n" in b: os.write(self.fd, b"\x1b[1;1R")
            if b"\x1b[c" in b: os.write(self.fd, b"\x1b[?62;c")
    def text(self, last=3000):
        t = self.raw.decode("utf8", "replace")
        t = re.sub(r"\x1b\[\d*C", " ", t); t = re.sub(r"\x1b\][^\x07\x1b]*(\x07|\x1b\\)", "", t); t = re.sub(r"\x1b[\[(>=][0-9;?<>=]*[ -/]*[@-~]?", "", t)
        return re.sub(r"[ \r\n]+", " ", t)[-last:]
    def type(self, s, enter=True):
        os.write(self.fd, s.encode())
        if enter: time.sleep(0.4); os.write(self.fd, b"\r")
    def close(self):
        """Stops only the process started here."""
        for s in (signal.SIGTERM, signal.SIGKILL):
            try: os.kill(self.pid, s)
            except ProcessLookupError: return
            for _ in range(20):
                try:
                    if os.waitpid(self.pid, os.WNOHANG)[0]: return
                except ChildProcessError: return
                time.sleep(0.1)
def wait(f, secs, step=0.2):
    end = time.time() + secs
    while time.time() < end:
        v = f()
        if v: return v
        time.sleep(step)
