"""Small synchronous LSP client with bounded response waits."""
import json
import os
import queue
import subprocess
import threading


class Client:
    def __init__(self, executable, root):
        environment = os.environ.copy()
        environment.pop("RILS_SYSROOT", None)
        self.process = subprocess.Popen(
            [str(executable)], cwd=root, env=environment,
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
        )
        self.messages = queue.Queue()
        self.next_id = 0
        self.reader = threading.Thread(target=self._read, daemon=True)
        self.reader.start()

    def _read(self):
        try:
            while True:
                headers = {}
                while line := self.process.stdout.readline():
                    if line == b"\r\n":
                        break
                    key, value = line.decode("ascii").split(":", 1)
                    headers[key.lower()] = value.strip()
                if not line:
                    raise EOFError("analyzer closed its output")
                length = int(headers["content-length"])
                data = self.process.stdout.read(length)
                self.messages.put(json.loads(data))
        except Exception as error:
            self.messages.put(error)

    def notify(self, method, params):
        self._send({"jsonrpc": "2.0", "method": method, "params": params})

    def _send(self, message):
        data = json.dumps(message).encode("utf-8")
        self.process.stdin.write(f"Content-Length: {len(data)}\r\n\r\n".encode("ascii") + data)
        self.process.stdin.flush()

    def request(self, method, params, on_notification=None):
        self.next_id += 1
        self._send({"jsonrpc": "2.0", "id": self.next_id, "method": method, "params": params})
        while True:
            message = self.messages.get(timeout=90)
            if isinstance(message, Exception):
                raise message
            if message.get("id") == self.next_id:
                if "error" in message:
                    raise RuntimeError(message["error"])
                return message["result"]
            if message.get("method") == "window/showMessage":
                raise RuntimeError(message["params"])
            if on_notification and "method" in message:
                on_notification(message)

    def close(self):
        try:
            if self.process.poll() is None:
                self.request("shutdown", None)
                self.notify("exit", None)
                self.process.wait(timeout=10)
        finally:
            if self.process.poll() is None:
                self.process.kill()
                self.process.wait()
            self.process.stdin.close()
            self.reader.join(timeout=2)
            self.process.stdout.close()
