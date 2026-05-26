---
name: distributed-consensus-validator
description: Analyzes asynchronous state machines, network loop boundaries, log replication, and heartbeat mechanisms. Automatically triggers when reviewing distributed consensus protocols (like Raft, Paxos, or multi-replica coordination).
---

# Distributed Consensus Validator Skill

When reviewing distributed state transitions, network communication loops, or replication code, you must strictly audit the codebase against the following failure modes.

## Critical Verification Checklist

1. **Partial Partition Resiliency**
   - Check how the system behaves if a node can hear the leader but cannot hear other peers.
   - Ensure network timeout configurations explicitly account for transient network drops without triggering cascading re-elections.

2. **Asynchronous State Guardrails**
   - In async loops (Tokio tasks in Rust or Goroutines in Go), verify that state transitions (e.g., Follower -> Candidate -> Leader) are completely atomic.
   - Ensure that stale RPC responses (delayed terms/epochs) are instantly dropped and cannot overwrite newer local state.

3. **Split-Brain Prevention**
   - Explicitly calculate and enforce strict quorum boundaries ($Q = \lfloor N/2 \rfloor + 1$) on every configuration change or log commitment path.
   - Flag any logic where a sub-quorum of nodes can acknowledge a write to a client.

## Code Gen Constraints
- Never emit code that blocks an async runtime thread with synchronous I/O or sleep calls.
- Always include explicit context propagation headers when handling inter-node RPC messages.
