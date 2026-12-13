---
id: task-30
title: Adaptive lane CV rate limiter
status: To Do
assignee: []
created_date: '2026-12-13 19:50'
updated_date: '2026-12-13 19:50'
labels:
  - midi
  - performance
  - modulation
dependencies: []
priority: medium
ordinal: 600
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Lane CV emission is throttled by a fixed `MIN_EMIT_MS` in
`src/core/consumers/lane.rs`. A fixed cap is wrong in both directions: a
single LFO could run far faster without loading the bus, while a full patch
of eight free-running lanes needs a lower rate than the cap allows on
hardware.

Make the interval adaptive from output backpressure instead of a constant.
`Core` owns the `OutputSender`, so queue depth is a direct measure of
"production exceeds transport": the host's virtual port stays empty and runs
at full rate, while a saturated UART or USB-MIDI link fills the queue and
throttles.

Proposed shape:

- interval clamped to 5..=40 ms (200..25 Hz), starting at the current 10 ms
- every ~100 ms: read `queue_len / capacity`
  - above 75%: double the interval
  - below 25%: halve it
  - otherwise hold
- geometric steps with hysteresis so the loop settles in a few windows
- one interval shared by all lanes, so a busy lane cannot starve the others
- controller kept as a pure function `next_interval(fill, current)` so it is
  unit-testable; the host always runs at full rate and would not exercise the
  throttled path

Plumbing: a field on `Core`, a field on `ModLaneConsumer`, and a no-op
`SlotConsumer::set_lane_interval` so `Voice::advance` stays generic.

Consider a last-resort `try_send` drop for control messages: throttling
prevents filling the queue, but a stalled dispatcher still blocks the core on
a full `send().await`.

Optional follow-up: drop to MSB-only above ~50% fill to spend resolution
before rate.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Lane emission interval adapts to output queue depth within 5..=40 ms
- [ ] #2 Controller is a pure, unit-tested function with hysteresis
- [ ] #3 Host runs at full rate; a saturated transport throttles
- [ ] #4 No cross-task atomics and no new dependencies
<!-- AC:END -->
