#!/usr/bin/env python3
"""Starts one server, sends N calls at once with curl, reports successes, times and peak memory.
usage: load.py <label> <port> <rss limit MB> <N,N,..> <log file> -- <server command...>
The first number is run first, on the cold server."""
import os, re, subprocess, sys, tempfile, threading, time, urllib.request

label, port, limit, counts, log = sys.argv[1], int(sys.argv[2]), int(sys.argv[3]), sys.argv[4], sys.argv[5]
command = sys.argv[sys.argv.index("--") + 1:]
url = f"http://127.0.0.1:{port}/api/tags"
out = open(log, "w")
server = subprocess.Popen(command, stdout=out, stderr=out, cwd=os.path.dirname(log))


def rss():
    r = subprocess.run(["ps", "-o", "rss=", "-p", str(server.pid)], capture_output=True, text=True)
    return int(r.stdout.strip() or 0) // 1024


try:
    for _ in range(300):  # the port only: /api/tags would warm the pool
        import socket
        with socket.socket() as s:
            if s.connect_ex(("127.0.0.1", port)) == 0:
                break
        if server.poll() is not None:
            sys.exit(f"{label}: the server ended, see {log}")
        time.sleep(0.1)
    for at, n in enumerate(int(x) for x in counts.split(",")):
        if server.poll() is not None:
            print(f"{label}\t{n}\tnot run: server stopped\t-\t-\t-")
            continue
        with tempfile.NamedTemporaryFile("w", suffix=".curl", delete=False) as f:
            f.write(f'url = "{url}"\noutput = "/dev/null"\n' * n)
        peak, killed = [rss()], []
        curl = subprocess.Popen(
            ["curl", "-s", "-Z", "--parallel-immediate", "--parallel-max", "300", "-m", "300",
             "-w", "%{http_code} %{time_total} %{size_download} %{exitcode}\\n", "-K", f.name],
            stdout=subprocess.PIPE, text=True)

        def watch():
            while curl.poll() is None:
                peak[0] = max(peak[0], rss())
                if peak[0] > limit:
                    killed.append(1)
                    server.kill()
                    return
                time.sleep(0.2)

        w = threading.Thread(target=watch)
        w.start()
        started = time.time()
        said = curl.communicate()[0].split("\n")
        wall = time.time() - started
        w.join()
        os.unlink(f.name)
        calls = [x.split() for x in said if x]
        exits = sorted({x[3] for x in calls if x[0] == "000"})
        codes = {}
        for code, _, _, _ in calls:
            codes[code] = codes.get(code, 0) + 1
        times = sorted(float(t) for c, t, _, _ in calls if c == "200")
        shown = " ".join(f"{v}x{k}" for k, v in sorted(codes.items()))
        if exits:
            shown += f" (000 = no answer, curl exit {','.join(exits)})"
        if killed:
            shown += f" STOPPED at memory guard {limit} MB"
        p50 = f"{times[len(times) // 2]:.3f}" if times else "-"
        top = f"{times[-1]:.3f}" if times else "-"
        name = f"{n} cold" if at == 0 else str(n)
        print(f"{label}\t{name}\t{codes.get('200', 0)}/{n} ({shown})\tp50 {p50}\tmax {top}\twall {wall:.1f}\trss {peak[0]} MB", flush=True)
finally:
    server.kill()
    server.wait()
