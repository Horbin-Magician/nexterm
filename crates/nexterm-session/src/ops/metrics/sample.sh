# Nexterm read-only Linux snapshot. No user-supplied strings or shell rc files.
export LC_ALL=C
exec 2>/dev/null
[ "$(uname -s)" = Linux ] && [ -r /proc/uptime ] || exit 69
printf 'NEXTERM/1\n'
value() {
    IFS= read -r first < "$2" && printf '%s %s\n' "$1" "$first"
}
value BOOT /proc/sys/kernel/random/boot_id
value CPU /proc/stat
value UPTIME /proc/uptime
value LOAD /proc/loadavg
value KERNEL /proc/sys/kernel/osrelease
for file in /etc/os-release /usr/lib/os-release; do
    [ -r "$file" ] || continue
    while IFS= read -r line; do
        case "$line" in PRETTY_NAME=*) printf 'OS %s\n' "$line"; break;; esac
    done < "$file"
    break
done
while IFS= read -r line; do
    case "$line" in MemTotal:*|MemAvailable:*|SwapTotal:*|SwapFree:*) printf 'MEM %s\n' "$line";; esac
done < /proc/meminfo
if [ -r /proc/net/dev ]; then
    while IFS= read -r line; do
        case "$line" in *:*) printf 'NET %s\n' "$line";; esac
    done < /proc/net/dev
fi
df -kP / /tmp | while IFS= read -r row; do printf 'ROOT %s\n' "$row"; done
if [ "$1" = processes ]; then
    if command -v getconf >/dev/null; then
        printf 'PAGE %s\n' "$(getconf PAGESIZE)"
    fi
    if [ -r /proc/self/smaps ]; then
        while read -r field kb unit; do
            if [ "$field" = KernelPageSize: ]; then printf 'PAGE_KB %s\n' "$kb"; break; fi
        done < /proc/self/smaps
    fi
    n=0
    for file in /proc/[0-9]*/stat; do
        [ -r "$file" ] && IFS= read -r line < "$file" || continue
        n=$((n+1))
        if [ "$n" -gt 4096 ]; then printf 'MORE\n'; break; fi
        printf 'P %s\n' "$line"
    done
fi
printf 'END\n'
