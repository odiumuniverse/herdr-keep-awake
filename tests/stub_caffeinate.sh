#!/bin/sh
# Stands in for caffeinate: records "<pid> <args>" next to itself, then lives
# until it is sent SIGTERM.
echo "$$ $*" >> "$(dirname "$0")/starts.log"
trap 'kill "$child" 2>/dev/null; exit 0' TERM
sleep 600 &
child=$!
wait "$child"
