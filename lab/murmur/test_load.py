import subprocess
import sys
import time

import load
import psutil


def test_stop_ends_a_program_and_what_it_started():
    code = (
        "import subprocess, sys, time;"
        "subprocess.Popen([sys.executable, '-c', 'import time; time.sleep(60)']);"
        "time.sleep(60)"
    )
    p = subprocess.Popen([sys.executable, "-c", code])
    time.sleep(1.5)
    family = [p.pid] + [c.pid for c in psutil.Process(p.pid).children(recursive=True)]
    assert len(family) > 1
    load.stop([p])
    time.sleep(0.5)
    assert not any(psutil.pid_exists(pid) for pid in family)


def test_load_programs_end_by_themselves():
    p = subprocess.Popen([sys.executable, "-c", load.CPU, "0.5"])
    assert p.wait(10) == 0
