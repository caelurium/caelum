#!/bin/sh
[ "$#" = 2 ] && [ "$1" = transcribe ] && [ -f "$2" ] || exit 2
echo 'progress' >&2
echo '  A spoken prompt  '
