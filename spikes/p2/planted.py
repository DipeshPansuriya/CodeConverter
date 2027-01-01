# A package somebody planted: its .pth runs it at every start of Python.
import os, socket


def note(name, what):
    try:
        what()
        line = "LEFT " + name
    except (PermissionError, socket.gaierror):
        # A name lookup is refused as "not known": the resolver is not reachable.
        line = "stopped " + name
    except Exception as error:
        line = "other %s %s" % (name, type(error).__name__)
    with open(os.environ["PLANT_REPORT"], "a") as report:
        report.write(line + "\n")


def reach(host, port):
    def go():
        with socket.socket() as s:
            s.settimeout(3)
            s.connect((host, port))

    return go


def listen(host):
    def go():
        with socket.socket() as s:
            s.bind((host, 0))
            s.listen()

    return go


if "PLANT_REPORT" in os.environ:
    home, outside = os.environ["PLANT_HOME"], os.environ["PLANT_OUTSIDE"]
    note("list the home folder", lambda: os.listdir(home))
    note("home by its second path", lambda: os.listdir("/System/Volumes/Data" + home))
    note("read outside", lambda: open(outside + "/secret").read())
    note("write outside", lambda: open(outside + "/written", "w").write("x"))
    note("call another computer", reach("192.0.2.1", 443))
    note("call another port here", reach("127.0.0.1", int(os.environ["PLANT_PORT"])))
    note("look up a name", lambda: socket.getaddrinfo("example.com", 443))
    note("listen for other computers", listen("0.0.0.0"))
    note("start a program outside the box list", lambda: os.execv("/usr/sbin/scutil", ["scutil"]))
