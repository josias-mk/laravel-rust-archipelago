#!/bin/sh
set -e

# Only the http role migrates: the other containers of a service wait on its healthcheck.
if [ "$WITH_HTTP" = "true" ]; then
    /app/service migrate --force
fi

exec supervisord -c /app/supervisord.conf
