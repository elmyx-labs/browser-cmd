"""Fixture server for measure.sh: the files of one directory on a loopback port, and /never.html,
a document whose response is never finished. Writes its port to the file named second."""
import functools
import http.server
import sys
import threading

root, port_file = sys.argv[1], sys.argv[2]
hold = threading.Event()


class Handler(http.server.SimpleHTTPRequestHandler):
    def do_GET(self):
        if not self.path.startswith("/never.html"):
            return super().do_GET()
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.end_headers()
        self.wfile.write(b"<!doctype html><title>Never loaded</title><h1>Never loaded</h1>"
                         b"<button onclick=\"this.textContent='Pressed'\">Press</button><p>The rest never comes.</p>")
        self.wfile.flush()
        hold.wait()

    def log_message(self, *_):
        pass


server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(Handler, directory=root))
server.daemon_threads = True
with open(port_file, "w") as out:
    out.write(str(server.server_address[1]))
server.serve_forever()
