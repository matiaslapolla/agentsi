"""Drives the core of the guide shots for the shot of a conversation.

  desk.py <socket> desk <product>                 one owner question, a streamed reply and a few components
"""
import json
import socket
import sys
import time

sock, action = sys.argv[1], sys.argv[2]
s = socket.socket(socket.AF_UNIX)
s.connect(sock)
f = s.makefile("rw", buffering=1)
n = 0


def call(method, params):
    global n
    n += 1
    f.write(json.dumps({"jsonrpc": "2.0", "id": n, "method": method, "params": params}) + "\n")
    f.flush()
    while True:
        line = f.readline()
        if not line:
            raise SystemExit("desk.py: the core closed the socket")
        m = json.loads(line)
        if m.get("id") == n:
            if "error" in m:
                raise SystemExit(f"desk.py: {method}: {m['error']}")
            return m["result"]


if action == "desk":
    product = sys.argv[3]
    thread = call("threads.create", {"product": product})["thread"]["id"]
    call("threads.send", {"thread": thread, "text": "What waits for me this week, and how are we doing?"})
    time.sleep(4)  # the stub streams for about 1.5 s
    # The first agent of a conversation has its id as the session.
    views = [
        {"kind": "decisions", "ids": [1]},
        {"kind": "table", "title": "Cost by role this week", "columns": ["Role", "Runs", "Cost"],
         "rows": [["pm", "12", "$1.40"], ["dev", "30", "$4.10"]]},
        {"kind": "tickets", "ids": ["C001"]},
    ]
    for v in views:
        call("threads.show", {"session": thread, "view": v})
