"""Manual Unix probe: python3 fork_lock_probe.py EXISTING_PRIVATE_TEST_DIRECTORY.

Creates only a private temporary subdirectory. No exec, other process inspection,
network access, retries, or production data. Not part of the CI test suite.
"""
import fcntl
import os
import pathlib
import sys
import tempfile
import threading


def run(root, explicit_unlock):
    path = pathlib.Path(root) / 'owner.lock'
    owner = open(path, 'a+b')
    fcntl.flock(owner, fcntl.LOCK_EX | fcntl.LOCK_NB)
    assert not os.get_inheritable(owner.fileno()), 'expected CLOEXEC'
    release_r, release_w = os.pipe()
    entered_r, entered_w = os.pipe()
    child = []

    def fork_on_other_thread():
        pid = os.fork()
        if pid == 0:
            os.close(release_w)
            os.close(entered_r)
            os.write(entered_w, b'1')
            os.read(release_r, 1)
            os._exit(0)
        child.append(pid)

    worker = threading.Thread(target=fork_on_other_thread)
    worker.start()
    worker.join()
    os.close(release_r)
    os.close(entered_w)
    assert os.read(entered_r, 1) == b'1'
    os.close(entered_r)
    if explicit_unlock:
        fcntl.flock(owner, fcntl.LOCK_UN)
    owner.close()
    try:
        with open(path, 'a+b') as contender:
            try:
                fcntl.flock(contender, fcntl.LOCK_EX | fcntl.LOCK_NB)
                blocked = False
            except BlockingIOError:
                blocked = True
        print(f'explicit_unlock={explicit_unlock} child_still_alive=True blocked={blocked}', flush=True)
        assert blocked != explicit_unlock
    finally:
        os.write(release_w, b'1')
        os.close(release_w)
        _, status = os.waitpid(child[0], 0)
        assert status == 0
    with open(path, 'a+b') as contender:
        fcntl.flock(contender, fcntl.LOCK_EX | fcntl.LOCK_NB)


with tempfile.TemporaryDirectory(prefix='khor-fork-lock-', dir=sys.argv[1]) as root:
    run(root, False)
    run(root, True)
