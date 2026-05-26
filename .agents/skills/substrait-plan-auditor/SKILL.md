---
name: substrait-plan-auditor
description: Validates relational algebra parsing and plan translation patterns. Activates when editing the query planner, parsing Substrait protobuf components, or generating physical execution DAGs.
---

# Substrait Plan Lowering Auditor

## Evaluation Guidelines

1. **Operator Mapping Coverage**
   - When introducing or updating query compilation loops, verify that unknown or unhandled Substrait relation nodes explicitly fall back to a clean error variant instead of dropping silently.
   - Enforce explicit type-casting mapping between Substrait data types and internal columnar types to prevent runtime evaluation mismatches.

2. **Expression Tree Invariants**
   - Ensure recursive tree evaluation patterns for complex nested filters or projection expressions do not risk stack overflows; encourage iterative or arena-allocated evaluation structures for deep plans.
