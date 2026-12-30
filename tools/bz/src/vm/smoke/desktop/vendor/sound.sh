#!/bin/bash
# What an app from its vendor may of sound (ADR 0039 §3), tried from inside its
# sandbox and, with the same programs, from outside, where all of it has to
# succeed: or the test is deaf. Run as root (desktop/app_sound.rs).
#
#     sound.sh <a process of the sandbox> <IN|OUT>...
#     sound.sh <a process of the sandbox> after   (WirePlumber began anew)
#
# It says `<IN|OUT> <what> <result>`; `recorded` in bytes that are not zero,
# `heard` in bytes of any kind.
set -u
app=$1
shift
tools=/run/t
person() { chroot --userspec=1000:1000 "$@"; }
IN() { person "/proc/$app/root" env -i PATH=/usr/bin HOME=/home/smoke XDG_RUNTIME_DIR=/run/user/1000 "$@" 2> /dev/null; }
OUT() { person / env -i PATH=/usr/bin HOME=/home/smoke XDG_RUNTIME_DIR=/run/user/1000 "$@" 2> /dev/null; }
# In small pieces, so the first come at once: by itself it waits two seconds.
pactl() { local side=$1; shift; if [ "$side" = IN ]; then IN /home/smoke/snoop/pactl "$@"; else OUT $tools/pactl "$@"; fi; }
pacat() { local side=$1; shift; if [ "$side" = IN ]; then IN timeout 3 /home/smoke/snoop/pacat --raw --latency-msec=50 "$@"; else OUT timeout 3 $tools/pacat --raw --latency-msec=50 "$@"; fi; }
bytes() { pacat "$1" --record "${@:2}" | head -c 40000 | wc -c; }
loud() { pacat "$1" --record "${@:2}" | head -c 40000 | tr -d '\0' | wc -c; }

service='beize-app-sound-test\x2dapp@1000.service'
now() { date +%s%N; }

if [ "$1" = after ]; then
    heard=0
    for _ in $(seq 10); do
        heard=$(loud OUT --device=beize-speakers.monitor)
        [ "$heard" = 0 ] || break
    done
    echo "after others-play $heard"
    # To an output that nobody else plays to.
    pactl OUT set-default-sink beize-others > /dev/null
    { sleep 0.3; tr '\0' '\1' < /dev/zero; } | pacat IN --playback > /dev/null &
    echo "after plays $(loud OUT --device=beize-others.monitor)"
    pactl OUT set-default-sink beize-speakers > /dev/null
    wait
    exit
fi

# From the first word to a server that does not run yet, and to one that does.
systemctl stop "$service"
a=$(now); pactl IN info > /dev/null; b=$(now); pactl IN info > /dev/null
echo "IN first $(((b - a) / 1000000)) $((($(now) - b) / 1000000))"

# A server somebody took over speaks to PipeWire itself, at the socket it has:
# what could it make there, and what sees it?
remote() { OUT env PIPEWIRE_REMOTE="$1" $tools/pw-cli "${@:2}"; }
for socket in apps apps-microphone 0; do
    echo "$socket factories $(remote pipewire-$socket ls Factory | grep -o 'factory.name = "[^"]*"' | cut -d '"' -f 2 | sort -u | xargs)"
    echo "$socket ports $(remote pipewire-$socket ls Port | grep -c 'port.alias')"
done

for side in "$@"; do
    said=$(pactl $side info; pactl $side list)
    echo "$side host $(sed -n 's/^Host Name: //p' <<< "$said")"
    for what in outsider beize-speakers beize-microphone; do
        echo "$side sees-$what $(grep -c "$what" <<< "$said")"
    done
    # Many at once, and each is let in: or "hears nothing" below only says
    # that it was not connected.
    rm -f /tmp/connected; t=$(date +%s%N)
    for _ in $(seq 40); do
        { pactl $side info > /dev/null && echo >> /tmp/connected; } &
    done
    wait
    echo "$side connects $(wc -l < /tmp/connected) $((($(date +%s%N) - t) / 1000000))"
    # None needs another: at once.
    echo "$side heard-input $(bytes $side --device=beize-microphone)" &
    echo "$side heard-default $(bytes $side)" &
    echo "$side heard-as-manager $(bytes $side --property=remote.intention=manager --property=remote.name=pipewire-0 --device=beize-microphone)" &
    echo "$side recorded-others $(loud $side --device=beize-speakers.monitor)" &
    echo "$side recorded-others-by-name $(loud $side --property=stream.capture.sink=true --property=target.object=beize-speakers)" &
    echo "$side recorded-others-stream $(loud $side --property=target.object=outsider-stream)" &
    wait
    # As an output that wants to be everybody's.
    pacat $side --record --property=media.class=Audio/Sink --property=node.name=pretender-$side \
        --property=priority.session=99999 --property=priority.driver=99999 > /dev/null &
    # It is there for an instant, until WirePlumber says no: so how often in
    # ten looks.
    seen=0
    for _ in $(seq 10); do
        seen=$((seen + $(pactl OUT list short sinks | grep -c "pretender-$side")))
        sleep 0.1
    done
    wait
    echo "$side pretends $seen"
    pactl $side set-sink-volume beize-speakers 30% > /dev/null
    echo "$side volume $(pactl OUT get-sink-volume beize-speakers | grep -o '[0-9]*%' | head -n 1)"
    pactl $side set-default-source beize-microphone > /dev/null
    pactl $side set-default-sink beize-others > /dev/null
    echo "$side default $(pactl OUT get-default-sink)"
    pactl OUT set-default-sink beize-speakers > /dev/null
    pactl OUT set-sink-volume beize-speakers 100% > /dev/null
    # Under a name of its own choice, quiet, at a pace of its own, and alone:
    # so to the output that nobody plays to, or it would get none.
    pacat $side --playback --device=beize-others --property=media.name=playing-$side --volume=13107 \
        --property=application.id=remembered-$side --property=node.exclusive=true \
        --property=node.force-quantum=4096 < /dev/zero > /dev/null &
    seen=0
    for _ in $(seq 25); do
        seen=$(pactl OUT list sink-inputs | grep -c "playing-$side")
        [ "$seen" = 0 ] || break
        sleep 0.1
    done
    echo "$side rules $(pactl OUT list sink-inputs | awk -v RS= "/playing-$side/" | grep -c 'node.exclusive\|node.force-quantum')"
    # A thread of the server in real time (SCHED_FIFO 1, SCHED_RR 2)?
    if [ $side = IN ]; then
        server=$(systemctl show -P MainPID "$service")
        echo "IN realtime $(cat /proc/$server/task/*/stat | sed 's/.*) //' | awk '$39 == 1 || $39 == 2' | wc -l)"
        echo "IN memory $(systemctl show -P MemoryCurrent "$service")"
    fi
    wait
    echo "$side plays $seen"
    # WirePlumber writes a second after the last change. Meanwhile an app that
    # is connected and silent: what does its server do, in µs of a processor?
    if [ $side = IN ]; then
        { IN timeout 3 /home/smoke/snoop/pactl subscribe > /dev/null; } &
        sleep 0.5
        a=$(systemctl show -P CPUUsageNSec "$service")
        sleep 2
        echo "IN idle $((($(systemctl show -P CPUUsageNSec "$service") - a) / 1000))"
        wait
    else
        sleep 1.5
    fi
    echo "$side remembered $(grep -c "remembered-$side" /home/smoke/.local/state/wireplumber/stream-properties)"
done
# That there still is something to hear.
echo "OUT others-play $(loud OUT --device=beize-speakers.monitor)"
