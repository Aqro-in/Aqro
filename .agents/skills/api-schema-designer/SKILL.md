---
name: api-schema-designer
description: Architects production-grade OpenAPI 3.1 specifications, GraphQL SDL schemas with DataLoader caching, and gRPC Protobuf definitions.
trigger_conditions: ["design api", "openapi spec", "graphql schema", "grpc proto"]
tags: ["api", "rest", "graphql", "grpc", "backend"]
---

# REST, GraphQL & gRPC Protocol Architect Skill

## API Design Best Practices
1. **REST / OpenAPI 3.1**:
   - Strictly resource-oriented URLs with semantic HTTP verbs (`GET`, `POST`, `PUT`, `PATCH`, `DELETE`).
   - Use RFC 7807 `ProblemDetails` format for error responses.
   - Idempotency keys on state-mutating requests.
2. **GraphQL**:
   - Design mutation payloads with user errors in schema (`UserRegisterPayload { user, errors }`).
   - Implement DataLoader batching to prevent N+1 query bottlenecks.
3. **gRPC / Protocol Buffers**:
   - Backward compatible field tagging, explicit `optional` / `repeated` fields, and custom error details.
