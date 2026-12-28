# Task / persistent Shell vertical

`vertical.py` exercises real CLI, Node, gateway and PTY processes in a fresh private
directory beneath `--parent`. It creates a Task with an explicit execution device,
binds its existing Shell, sends one input, restarts both Node and gateway, resolves
the same Task binding, reconciles the original input receipt, reads during output
through eight independent controllers, reads the resulting file through the
authenticated file protocol, then verifies revocation rejects lookup and input.

```sh
python3 tests/tasks/vertical.py --task "$BIN/khor-task" --peer "$BIN/khor-peer" \
  --route "$BIN/khor-route" --node "$BIN/khor-node" \
  --host "$BIN/khor-session-host" --parent "$PRIVATE_TEST_PARENT"
```

Build the CLI with `--features tasks`. Run on the remote Linux test host; this is
not desktop rendering, a physical-device test, or a network-switching measurement.
The test retains `result.json` and process logs beneath its private directory.

The `bind_session` task action accepts `binding` containing `task`, `revision`,
`node`, `session`, and `generation`. `session` resolves that binding (`write` defaults to false; input/resume requests set it true). Only the
creator's current admission or local owner may access it; the gateway also checks
the current terminal grant for the requested read/write mode and the original host generation. Neither action
creates a Shell or grants permission. The Task definition must explicitly select
that device with capability `terminal`. Repeating the identical binding is
idempotent; replacement in the same revision is rejected. Revising the Task fences its old binding;
the new revision can be bound explicitly.

`khor-task terminal DATA BIND DEVICE HINT TASK_JSON ATTACHMENT read|write|resume`
resolves the binding before each connection and uses the existing selected-terminal
controller and input receipt protocol. It never resends input on reconnect.
Its first reply reports either the task lookup denial or terminal attachment state.
Following replies use the existing terminal JSON-line protocol.

Bindings use one bounded `session:<task>:<revision>` row per revision in the existing transactional store
and its existing capacity accounting. Existing task rows and their version remain
unchanged; old tasks have no binding. Older binaries reject the new actions, and
do not interpret these references as authorization. Binding does not claim a Task
is complete or turn a mutable file into a durable Task artifact.
