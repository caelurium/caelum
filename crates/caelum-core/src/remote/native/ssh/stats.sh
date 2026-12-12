set -eu
export LC_ALL=C
system=$(uname -s)
printf '%s\n' "$system"
case "$system" in
    Linux)
        head -n 1 /proc/stat
        sleep 1
        head -n 1 /proc/stat
        grep -E '^(MemTotal|MemAvailable):' /proc/meminfo
        ;;
    Darwin)
        /usr/sbin/sysctl -n hw.memsize
        /usr/bin/vm_stat
        # The second reading covers the sample interval. Never list processes.
        /usr/bin/top -l 2 -s 1 -n 0 -stats cpu | grep '^CPU usage:' | tail -n 1
        ;;
    *)
        echo 'Machine stats require Linux or macOS.' >&2
        exit 1
        ;;
esac
