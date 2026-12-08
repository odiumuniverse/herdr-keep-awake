#!/bin/sh
# Stands in for the herdr CLI. `agent list` prints the file in $STUB_AGENTS;
# $STUB_HERDR_FAIL makes every call fail the way a stopped server does.
if [ -n "$STUB_HERDR_FAIL" ]; then
  echo "herdr: could not connect to the server" >&2
  exit 1
fi
if [ "$1 $2" = "agent list" ]; then
  cat "$STUB_AGENTS"
  exit 0
fi
echo "stub herdr: unexpected call: $*" >&2
exit 2
