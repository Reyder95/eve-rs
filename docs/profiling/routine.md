# Profiling routine

Done after every step from Phase 3 on, and at the end of every phase. Takes about 10 minutes.

The numbers are in the launcher's Server tab. The peaks start over when the server restarts, and
are gone once it stops, so write them down first.

## Before

- Start the server from the launcher. The first start after the game data changes doesn't count:
  stop the server and start it again.
- Use the same two characters every time, both docked in the same station.
- Close other heavy programs.

## Part 1: The same every time

| # | Do this | Write down |
|---|---|---|
| 1 | Start the server and wait 1 minute | RAM, peak RAM, CPU |
| 2 | Log in the first character and wait 1 minute | RAM, CPU |
| 3 | Log in the second character and wait 1 minute | RAM, CPU |
| 4 | On the first: open the inventory, the character sheet, the wallet and Show Info on yourself | |
| 5 | On the first: move 5 items to the ship and back, then switch ships and back | |
| 6 | From Phase 3 on, both: undock, warp to a planet, warp back and dock | |
| 7 | From Phase 3 on, both: undock, jump through a stargate, jump back and dock | |
| 8 | Wait 1 minute | RAM, peak RAM, CPU, peak CPU |
| 9 | Log off both and wait 1 minute | RAM |

RAM in 9 should be close to RAM in 1. If it's higher every time, the server isn't freeing memory.

## Part 2: What the step added

Play for 5 minutes with what the step added, then write down RAM, peak RAM, CPU and peak CPU, and
what you did.

## Results

Copy this into the phase's report:

```
### Step 3.1: name of the step

Build: dev or release
Commit:

| When | RAM | Peak RAM | CPU | Peak CPU |
|---|---|---|---|---|
| 1. Server started | | | | |
| 2. One player | | | | |
| 3. Two players | | | | |
| 8. After the routine | | | | |
| 9. Logged off | | | | |
| Part 2 | | | | |

Part 2:
Notes:
```

Only compare dev builds with dev builds, and release builds with release builds.
