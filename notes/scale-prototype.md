# Scale prototype (plan step 0.7)

Before building the real server, we tested whether its threading design holds up: one actor per
solar system, talking only through mailboxes. The prototype is in `tools/scale`. It's throwaway
code with fake ships and no networking, but it stays in the repo so we can re-run it when the
real per-ship work exists.

Measured on 2026-12-24, on Windows 11 with 24 cores, in release builds.

## What the prototype simulates

- **Systems** are actors on Tokio's multithreaded runtime. Each ticks once a second.
- **Spots** are places in a system: the sun, planets, stations, belts and gates, spread across
  40 AU. Everyone at the same spot sees everyone else there, like EVE's bubbles.
- **Ships** stay at a spot for 30 to 300 seconds, moving about within 100 km and giving a new
  order about every 10 seconds. Then they warp to another spot. Warp time follows the shape of
  EVE's warp: an exponential speed-up, a cruise at 2 to 6 AU/s, and an exponential slow-down.
  A 10 AU warp at 3 AU/s takes about 33 seconds.
- **Gates** link systems. A ship landing on a gate jumps half the time. It's sent as a message to
  the other system's mailbox and lands on the gate leading back.
- **Updates** stand in for the real network work. Each tick, each spot's changes (new orders,
  and the full state of ships that just landed) are encoded once with our `wire` encoder and
  copied into the send queue of every pilot there. A ship that lands also gets the full state of
  everyone already at the spot.

The ship state and orders are stand-ins, roughly shaped like EVE's. The real formats come in
Phase 3.

## Running it

```
cargo run --release -p scale -- cluster [pilots] [systems] [seconds]
cargo run --release -p scale -- crowd [seconds] [ship counts...]
```

Release mode matters: a debug build is many times slower.

## Results

### Spread out across a cluster

Measured before updates were added (step 2), so these show the cost of the actors themselves.

| | 15,000 pilots, 3,000 systems | 150,000 pilots, 30,000 systems |
|---|---|---|
| Tick time, median | 200 ns | 300 ns |
| Ticking, all systems together | 0.8 ms each second | 8.5 ms each second |
| Tick lateness, 99th percentile / worst | 16 ms / 17 ms | 19 ms / 23 ms |
| Jumps between systems | 6 a second | 97 a second |
| Ships accounted for at the end | 15,000 of 15,000 | 150,000 of 150,000 |
| Memory | 26 MB (about 1.3 KB a pilot) | 152 MB (about 1 KB a pilot) |
| CPU | 2% of one core | 28% of one core |

- The work grows in line with the load. Ten times the pilots is about ten times the ticking.
- No ship was lost or duplicated passing between actors.
- Lateness has a floor of about 16 ms, which is Windows' timer step, not load. At 30,000
  systems it rose a little above that floor, because every system wakes at the same moment.

### Crowded into one spot

| Ships | Tick median | Tick 99th | Latest start | Sent a tick | View changes a tick |
|---|---|---|---|---|---|
| 100 | 87 µs | 163 µs | 16 ms | 40.5 KB | 168 |
| 300 | 385 µs | 480 µs | 15 ms | 414 KB | 1,542 |
| 1,000 | 2.3 ms | 2.8 ms | 17 ms | 4.5 MB | 14,726 |
| 2,000 | 7.2 ms | 8.3 ms | 16 ms | 18.1 MB | 56,478 |

- Bytes sent and view changes grow with the square of the ship count: twice the ships is four
  times the bytes. Everyone sees everyone, so no design avoids this.
- Tick time grows a little slower than the square, but gets closer as copying bytes takes over.
- At 2,000 ships a tick uses 7 ms of its 1,000 ms budget. Following the square, one system's CPU
  would run out at around 20,000 ships.
- Bandwidth runs out first. 2,000 ships send about 18 MB a second, or 9 KB a second per client.
  5,000 would send about 110 MB a second, close to 1 Gbit/s. The EVE client also struggles to
  draw thousands of ships, which is why CCP added Time Dilation for big fights.

## Decisions for the real server

1. **One actor per solar system.** The overhead is small, and handing pilots between actors held
   up at 150,000 pilots. Only systems with someone in them are loaded.
2. **A default population cap of 2,000 per system**, as a setting. The prototype leaves out
   combat, the real state formats and real sockets, so we assume the real per-ship work is about
   ten times what we measured. That puts 2,000 ships at about 70 ms a tick, which is
   comfortable, and 5,000 at about 450 ms, which isn't. We re-measure in Phases 3 and 4.
3. **The cap works like playerbots' `maxPerSystem`.** Playerbots defaults to 100 bots per system
   (at most 300) on EveJS. It stops bots entering space in a full system, and its director moves
   bots already there out. We do the same with a higher limit: past the cap no more pilots come
   in, and bots are steered out until the system drains to about 75% (1,500). Bots should also
   avoid choosing a full system as a destination in the first place.
4. **Spread system ticks across the second.** Give each system its own offset so they never all
   wake at once.
5. **Measure tick lateness in the real server.** Well above about 16 ms means the threads aren't
   keeping up.
6. **Encode once per bubble, copy to each client.** The cost that grows with the square of the
   ship count is in sending, so sending has to stay efficient.
7. **Unbounded mailboxes between systems, for now.** A tick never waits on another system, so
   two systems can't stall each other. If a mailbox ever grows without end, that's a bug to find,
   not a reason to block.

## What this doesn't tell us

- How the real per-ship work compares to the stand-in. Phase 3 brings real movement and space
  updates, and Phase 4 brings combat. Re-run `crowd` then.
- How EveJS compares. A fair comparison is EveJS with playerbots against our server with the
  same bot counts, once ours can host bots.
- Anything about Linux or Docker. The timer floor in particular will be different there.
