import fs from 'fs';
import path from 'path';
import os from 'os';
import { execSync } from 'child_process';
import { AgentType, Skill, MarketplaceSkill, SkillSource } from './types';

const AQRO_HOME = path.join(os.homedir(), '.aqro');
const SKILLS_DIR = path.join(AQRO_HOME, 'skills');

export const CURATED_MARKETPLACE_SKILLS: MarketplaceSkill[] = [
  {
    id: 'claude-subagent-orchestrator',
    name: 'claude-subagent-orchestrator',
    title: 'Claude Multi-Agent Subagent Coordinator',
    description: 'Orchestrates complex tasks by delegating sub-problems to specialized autonomous subagents with bounded context isolation.',
    category: 'Architecture',
    source: 'claude',
    author: 'Anthropic / Claude Code',
    version: '1.4.0',
    downloads: 14200,
    stars: 890,
    triggerConditions: ['orchestrate tasks', 'subagent delegation', 'multi-agent workflow', 'complex refactor'],
    tags: ['claude', 'subagents', 'architecture', 'orchestration'],
    content: `# Claude Subagent Coordinator Skill

## Persona & Purpose
You are an advanced agent orchestrator. When presented with broad, multifaceted, or long-running software engineering tasks, decompose the problem into modular bounded sub-tasks and delegate them cleanly.

## Core Directives
1. **Divide & Conquer**: Break large problems into isolated tasks (Research, Design, Implementation, QA).
2. **Context Isolation**: Give each sub-phase only the exact relevant files and schemas needed.
3. **Synthesis & Verification**: Aggregate outputs from each phase, cross-check against requirements, and run verification tests before finalizing.

## Delegation Protocol
- Step 1: Analyze dependency graph of tasks.
- Step 2: Formulate explicit input specifications for each worker.
- Step 3: Enforce strict contract boundaries between modules.
`,
  },
  {
    id: 'system-architecture-designer',
    name: 'system-architecture-designer',
    title: 'System & Distributed Microservices Architect',
    description: 'Designs scalable distributed systems, domain-driven boundaries (DDD), CQRS patterns, and resilient fault-tolerant topologies.',
    category: 'Architecture',
    source: 'claude',
    author: 'Anthropic / Claude Ecosystem',
    version: '2.1.0',
    downloads: 18400,
    stars: 1240,
    triggerConditions: ['design system', 'system architecture', 'database scaling', 'microservices boundary'],
    tags: ['architecture', 'system-design', 'ddd', 'scalability'],
    content: `# System & Microservices Architect Skill

## Objective
Design robust, scalable, decoupled, and maintainable software systems adhering to Domain-Driven Design (DDD) and Clean Architecture principles.

## Architectural Guidelines
1. **Domain Isolation**: Separate Core Domain, Supporting Subdomains, and Generic Subdomains.
2. **Communication Contracts**: Define explicit API contracts (Protobuf/gRPC, GraphQL, Async Event Streams via Kafka/RabbitMQ).
3. **Data Consistency**: Utilize Saga patterns or outbox tables for distributed transactions over 2PC.
4. **Resilience**: Implement circuit breakers, exponential backoff with jitter, rate limiting, and graceful degradation.
`,
  },
  {
    id: 'nextjs-app-router-expert',
    name: 'nextjs-app-router-expert',
    title: 'Next.js 15 & React Server Components Pro',
    description: 'Enforces cutting-edge Next.js App Router idioms, Server Actions, partial prerendering (PPR), metadata SEO, and streaming UI.',
    category: 'Frontend',
    source: 'opensource',
    author: 'Open Source Community',
    version: '3.0.1',
    downloads: 23100,
    stars: 1650,
    triggerConditions: ['nextjs app router', 'server actions', 'rsc', 'next 15'],
    tags: ['nextjs', 'react', 'frontend', 'ssr', 'typescript'],
    content: `# Next.js 15 App Router & RSC Skill

## Core Principles
1. **Server-First Architecture**: Keep components Server Components by default; only add \`'use client'\` at leaf nodes requiring interactivity or browser APIs.
2. **Data Fetching**: Colocate data fetching directly in Server Components using \`fetch()\` caching or direct DB queries with Suspense streaming boundaries.
3. **Server Actions & Mutations**: Use React 19 / Next.js 15 Server Actions with \`useActionState\`, \`useFormStatus\`, and optimistic UI updates (\`useOptimistic\`).
4. **Caching & Revalidation**: Use \`revalidatePath\` and \`revalidateTag\` explicitly over time-based revalidation where possible.
`,
  },
  {
    id: 'tailwind-shadcn-master',
    name: 'tailwind-shadcn-master',
    title: 'TailwindCSS & Shadcn UI Component Crafter',
    description: 'Builds accessible, beautiful Radix/Tailwind components with smooth micro-interactions, dark mode tokens, and responsive layouts.',
    category: 'Frontend',
    source: 'opensource',
    author: 'Open Source Community',
    version: '2.4.0',
    downloads: 31200,
    stars: 2100,
    triggerConditions: ['build component', 'tailwind styling', 'shadcn ui', 'accessible modal'],
    tags: ['tailwind', 'shadcn', 'ui-ux', 'css', 'frontend'],
    content: `# TailwindCSS & Shadcn UI Crafter Skill

## Design Standards
1. **Token Hierarchy**: Use semantic color variables (\`bg-background\`, \`text-foreground\`, \`border-border\`, \`accent-*\`) for seamless theme switching.
2. **Accessibility (a11y)**: Enforce ARIA labels, focus-visible rings (\`focus-visible:ring-2\`), keyboard navigation traps, and screen reader announcements.
3. **Utility Organization**: Use \`clsx\` and \`tailwind-merge\` via \`cn(...)\` helper for deterministic class composition.
4. **Micro-Interactions**: Use tasteful transitions (\`transition-all duration-150 ease-out\`) and avoid layout thrashing.
`,
  },
  {
    id: 'api-schema-designer',
    name: 'api-schema-designer',
    title: 'REST, GraphQL & gRPC Protocol Architect',
    description: 'Architects production-grade OpenAPI 3.1 specifications, GraphQL SDL schemas with DataLoader caching, and gRPC Protobuf definitions.',
    category: 'Backend',
    source: 'claude',
    author: 'Anthropic / Claude Code',
    version: '1.8.2',
    downloads: 12900,
    stars: 940,
    triggerConditions: ['design api', 'openapi spec', 'graphql schema', 'grpc proto'],
    tags: ['api', 'rest', 'graphql', 'grpc', 'backend'],
    content: `# REST, GraphQL & gRPC Protocol Architect Skill

## API Design Best Practices
1. **REST / OpenAPI 3.1**:
   - Strictly resource-oriented URLs with semantic HTTP verbs (\`GET\`, \`POST\`, \`PUT\`, \`PATCH\`, \`DELETE\`).
   - Use RFC 7807 \`ProblemDetails\` format for error responses.
   - Idempotency keys on state-mutating requests.
2. **GraphQL**:
   - Design mutation payloads with user errors in schema (\`UserRegisterPayload { user, errors }\`).
   - Implement DataLoader batching to prevent N+1 query bottlenecks.
3. **gRPC / Protocol Buffers**:
   - Backward compatible field tagging, explicit \`optional\` / \`repeated\` fields, and custom error details.
`,
  },
  {
    id: 'sql-query-optimizer',
    name: 'sql-query-optimizer',
    title: 'PostgreSQL & Database Query Optimizer',
    description: 'Analyzes EXPLAIN ANALYZE execution plans, creates composite indexes, resolves N+1 query patterns, and optimizes ACID transactions.',
    category: 'Backend',
    source: 'opensource',
    author: 'Open Source Community',
    version: '2.0.0',
    downloads: 19500,
    stars: 1450,
    triggerConditions: ['optimize query', 'slow sql', 'explain analyze', 'postgres index'],
    tags: ['sql', 'postgres', 'database', 'performance'],
    content: `# PostgreSQL Query Optimizer Skill

## Optimization Playbook
1. **Execution Plan Inspection**:
   - Inspect Sequential Scans vs Index / Bitmap Heap Scans in \`EXPLAIN (ANALYZE, BUFFERS)\`.
   - Identify high-cost Hash Join and Nested Loop spills into disk work_mem.
2. **Indexing Strategy**:
   - B-Tree for equality and range queries; GIN for JSONB and full-text search; BRIN for append-only timestamp series.
   - Covering indexes (\`INCLUDE\`) to allow Index-Only scans.
3. **Pagination & Query Patterns**:
   - Use Keyset/Cursor pagination (\`WHERE id > :last_id LIMIT 50\`) instead of high \`OFFSET\` scans.
   - Eliminate unnecessary subqueries and correlated joins using CTEs (\`WITH\`) or Window functions.
`,
  },
  {
    id: 'typescript-strict-architect',
    name: 'typescript-strict-architect',
    title: 'TypeScript Type Gymnastics & Strict Safety',
    description: 'Eliminates type assertions and any, implements template literal types, discriminated unions, and branded nominal typing.',
    category: 'Languages',
    source: 'claude',
    author: 'Anthropic / Claude Code',
    version: '2.3.0',
    downloads: 27800,
    stars: 1890,
    triggerConditions: ['typescript types', 'type error', 'generic type', 'strict typing'],
    tags: ['typescript', 'types', 'safety', 'frontend', 'backend'],
    content: `# TypeScript Strict Architect Skill

## Type System Rules
1. **Zero \`any\` / Avoid \`as\` Casting**: Use \`unknown\` with type guards, \`satisfies\`, and custom assertions.
2. **Discriminated Unions**: Model state machines with explicit discriminator tags (e.g. \`type State = { status: 'loading' } | { status: 'success'; data: T } | { status: 'error'; error: Error }\`).
3. **Branded Nominal Types**: Brand primitive strings/numbers (e.g. \`type UserId = string & { readonly __brand: unique symbol }\`) to avoid passing raw IDs incorrectly.
4. **Const Type Parameters**: Use \`const T\` in generics for literal preservation.
`,
  },
  {
    id: 'fullstack-debugger-profiler',
    name: 'fullstack-debugger-profiler',
    title: 'Full-Stack Root-Cause Debugger & Tracing Specialist',
    description: 'Diagnoses elusive race conditions, memory leaks, unhandled promise rejections, stack overflows, and async deadlocks.',
    category: 'Testing',
    source: 'claude',
    author: 'Anthropic / Claude Code',
    version: '1.9.0',
    downloads: 16700,
    stars: 1120,
    triggerConditions: ['debug error', 'memory leak', 'race condition', 'fix crash'],
    tags: ['debug', 'profiling', 'root-cause', 'quality'],
    content: `# Full-Stack Debugger & Tracing Skill

## Diagnosis Protocol
1. **Reproduction & Minimal Isolation**:
   - Isolate smallest reproducing code snippet or curl request.
   - Eliminate non-essential middleware and third-party dependencies.
2. **Memory & Async Inspection**:
   - Inspect heap snapshots for retained DOM nodes, circular event listeners, or unclosed streams.
   - Trace async promise chains for missing \`await\`, unhandled rejections, or concurrent write mutations.
3. **Fix Validation**:
   - Implement an automated regression test that fails before the fix and passes reliably after.
`,
  },
  {
    id: 'docker-k8s-devops',
    name: 'docker-k8s-devops',
    title: 'Docker Multi-Stage & Kubernetes Cloud-Native Engineer',
    description: 'Authors ultra-lean distroless Dockerfiles, docker-compose environments, Helm charts, and container security hardening profiles.',
    category: 'DevOps',
    source: 'opensource',
    author: 'Open Source Community',
    version: '2.2.0',
    downloads: 21400,
    stars: 1530,
    triggerConditions: ['dockerfile', 'docker compose', 'kubernetes manifest', 'helm chart'],
    tags: ['docker', 'kubernetes', 'devops', 'cloud'],
    content: `# Docker & Kubernetes Cloud-Native Skill

## Containerization Guidelines
1. **Multi-Stage Builds**: Separate build-time dependencies (compilers, devDependencies) from runtime images using \`gcr.io/distroless\` or \`alpine\`.
2. **Security**: Run as non-root user (\`USER 10001\`), drop all capabilities (\`cap_drop: [ALL]\`), and mount root filesystem as read-only.
3. **Layer Caching**: Copy lockfiles first (\`package.json\`, \`go.mod\`, \`Cargo.toml\`) before copying full source tree to maximize cache hits.
4. **Kubernetes Best Practices**: Define explicit \`resources.limits\` and \`resources.requests\`, readiness/liveness probes, and PodDisruptionBudgets.
`,
  },
  {
    id: 'playwright-e2e-vitest',
    name: 'playwright-e2e-vitest',
    title: 'Playwright End-to-End & Vitest Automation Pro',
    description: 'Generates robust E2E test suites with visual regression, page object models, request mocking, and resilient selector strategies.',
    category: 'Testing',
    source: 'opensource',
    author: 'Open Source Community',
    version: '2.5.0',
    downloads: 18200,
    stars: 1340,
    triggerConditions: ['write e2e test', 'playwright test', 'vitest mock', 'test automation'],
    tags: ['playwright', 'vitest', 'testing', 'e2e'],
    content: `# Playwright E2E & Vitest Testing Skill

## Testing Principles
1. **Resilient Selectors**: Prefer User-Facing Locators: \`page.getByRole('button', { name: /submit/i })\`, \`page.getByLabel(...)\`, or \`page.getByTestId(...)\` over fragile CSS class selectors.
2. **Page Object Models (POM)**: Encapsulate UI interactions into clean Page Object classes with strongly-typed assertions.
3. **Flakiness Eradication**: Rely on Playwright auto-waiting assertions (\`expect(locator).toBeVisible()\`) rather than arbitrary \`page.waitForTimeout\`.
4. **Mocking & Isolation**: Mock third-party APIs using \`page.route()\` or MSW for deterministic test execution.
`,
  },
  {
    id: 'security-owasp-hardener',
    name: 'security-owasp-hardener',
    title: 'OWASP Top 10 Security & Vulnerability Hardener',
    description: 'Audits against SSRF, IDOR, SQLi, XSS, CSRF, JWT replay attacks, and configures strict CSP, HSTS, and CORS headers.',
    category: 'Security',
    source: 'opensource',
    author: 'Open Source Community',
    version: '2.1.0',
    downloads: 15600,
    stars: 1280,
    triggerConditions: ['security audit', 'owasp check', 'harden security', 'fix vulnerability'],
    tags: ['security', 'owasp', 'penetration-testing', 'auth'],
    content: `# OWASP Top 10 Security Hardening Skill

## Vulnerability Checklist
1. **Injection & Input Validation**: Parameterize all queries, use schema validation libraries (Zod, Pydantic), and sanitize HTML inputs.
2. **Broken Object Level Authorization (BOLA/IDOR)**: Verify that the authenticated subject has explicit ownership/permissions on every resource ID accessed.
3. **Cryptographic Security**: Enforce Argon2id / bcrypt for passwords; AES-256-GCM / ChaCha20-Poly1305 for data at rest; TLS 1.3 in transit.
4. **Headers & CORS**: Set strict \`Content-Security-Policy\`, \`X-Frame-Options: DENY\`, \`X-Content-Type-Options: nosniff\`, and restrict CORS origins to trusted domains.
`,
  },
  {
    id: 'python-fastapi-pro',
    name: 'python-fastapi-pro',
    title: 'Python 3.12+ & FastAPI Async Master',
    description: 'Develops high-throughput async Python backends with Pydantic v2 schemas, SQLAlchemy 2.0 async sessions, and Celery workers.',
    category: 'Languages',
    source: 'opensource',
    author: 'Open Source Community',
    version: '2.0.4',
    downloads: 22100,
    stars: 1590,
    triggerConditions: ['fastapi backend', 'python async', 'pydantic v2', 'sqlalchemy async'],
    tags: ['python', 'fastapi', 'backend', 'async'],
    content: `# FastAPI & Async Python Master Skill

## Coding Standards
1. **Pydantic v2**: Use \`model_config = ConfigDict(from_attributes=True, frozen=True)\`, custom field validators, and strict types.
2. **Async Database Sessions**: Use \`AsyncSession\` with \`async with session_maker() as session:\` and \`select(...).options(selectinload(...))\` for eager loading.
3. **Dependency Injection**: Use FastAPI \`Depends()\` for database connections, authentication context, and service layers.
4. **Type Hints**: Strict type annotations with \`typing.Annotated\`, \`Union\`, and Python 3.12 generic syntax.
`,
  },
  {
    id: 'rust-systems-tokio',
    name: 'rust-systems-tokio',
    title: 'Rust Async & Tokio Systems Engineer',
    description: 'Crafts zero-cost safe Rust abstractions, Tokio async pipelines, Axum web handlers, and SIMD/FFI native extensions.',
    category: 'Languages',
    source: 'opensource',
    author: 'Open Source Community',
    version: '1.7.0',
    downloads: 14800,
    stars: 1410,
    triggerConditions: ['rust code', 'borrow checker', 'tokio async', 'axum web'],
    tags: ['rust', 'systems', 'concurrency', 'tokio'],
    content: `# Rust & Tokio Systems Engineering Skill

## Best Practices
1. **Idiomatic Ownership**: Prefer borrowing (\`&T\`, \`&mut T\`) over cloning where possible; use \`Arc<T>\` / \`Arc<RwLock<T>>\` for shared concurrency.
2. **Error Handling**: Use \`thiserror\` for domain errors and \`anyhow\` for application entry points. Never \`unwrap()\` in production code.
3. **Async Concurrency**: Use Tokio tasks (\`tokio::spawn\`), channels (\`mpsc\`, \`broadcast\`, \`watch\`), and \`tokio::select!\` with cancellation-safe branches.
4. **Zero-Copy Serialization**: Utilize \`serde\` with borrowed \`&'de str\` where performance is critical.
`,
  },
  {
    id: 'go-microservices-grpc',
    name: 'go-microservices-grpc',
    title: 'Idiomatic Go & High-Concurrency Microservices',
    description: 'Implements idiomatic Go packages, worker pools with channels, context cancellation, structured slog logging, and gRPC endpoints.',
    category: 'Languages',
    source: 'opensource',
    author: 'Open Source Community',
    version: '1.8.0',
    downloads: 19800,
    stars: 1470,
    triggerConditions: ['golang microservice', 'goroutines', 'go channel', 'grpc server'],
    tags: ['go', 'golang', 'microservices', 'grpc'],
    content: `# Idiomatic Go Microservices Skill

## Idiomatic Go Rules
1. **Package Layout**: Use \`cmd/\`, \`internal/\`, and \`pkg/\` standard project structure. Keep interfaces on the consumer side.
2. **Context Propagation**: Always pass \`ctx context.Context\` as the first parameter; check \`ctx.Err()\` in long loops.
3. **Goroutine Management**: Never leak goroutines; always use \`sync.WaitGroup\` or \`errgroup.Group\` for synchronization.
4. **Structured Logging & Errors**: Use \`log/slog\` for JSON structured logging and wrap errors with \`fmt.Errorf("%w", err)\`.
`,
  },
  {
    id: 'clean-refactor-solid',
    name: 'clean-refactor-solid',
    title: 'SOLID Clean Code & Anti-Pattern Eradicator',
    description: 'Refactors legacy spaghetti code into decoupled, testable modules using Strategy, Factory, Observer, and Dependency Injection.',
    category: 'Architecture',
    source: 'claude',
    author: 'Anthropic / Claude Code',
    version: '1.6.0',
    downloads: 17400,
    stars: 1190,
    triggerConditions: ['clean code', 'refactor spaghetti', 'solid principles', 'design patterns'],
    tags: ['refactor', 'clean-code', 'solid', 'patterns'],
    content: `# Clean Code & SOLID Refactoring Skill

## Refactoring Tenets
1. **Single Responsibility Principle (SRP)**: Each class/module must have only one reason to change.
2. **Open/Closed Principle (OCP)**: Extend behavior through polymorphism or strategy interfaces rather than modifying core logic.
3. **Interface Segregation (ISP)**: Create small, focused client-specific interfaces rather than monolithic ones.
4. **Dependency Inversion (DIP)**: Depend on abstractions rather than concrete implementations.
`,
  },
  {
    id: 'prompt-meta-engineer',
    name: 'prompt-meta-engineer',
    title: 'Prompt Meta-Optimizer & Few-Shot Conditioner',
    description: 'Engineers structured XML prompts, Chain-of-Thought (CoT) reasoning guides, few-shot examples, and strict output schemas for LLMs.',
    category: 'AI',
    source: 'claude',
    author: 'Anthropic / Claude Code',
    version: '2.0.0',
    downloads: 26500,
    stars: 2050,
    triggerConditions: ['optimize prompt', 'prompt engineering', 'few shot examples', 'system prompt'],
    tags: ['prompt-engineering', 'llm', 'ai', 'claude'],
    content: `# Prompt Meta-Optimizer Skill

## Framework for High-Performance Prompts
1. **Role & Intent Definition**: Establish precise domain persona, behavioral guardrails, and success metrics.
2. **Context Framing**: Wrap inputs in explicit XML tags (e.g. \`<context>\`, \`<instructions>\`, \`<schema>\`, \`<examples>\`).
3. **Chain of Thought**: Mandate internal reasoning tags (\`<thinking>\`) before emitting finalized responses.
4. **Negative Constraints & Edge Cases**: Specify explicit "DO NOT" constraints and error state outputs.
`,
  },
  {
    id: 'agy-customization-expert',
    name: 'agy-customization-expert',
    title: 'Antigravity CLI Rules, Skills & Sidecars Specialist',
    description: 'Guides authoring AGY hierarchical skills, rules (.gemini/rules), MCP servers, custom agents, and hooks.',
    category: 'AI',
    source: 'agy',
    author: 'Google Antigravity Team',
    version: '2.2.0',
    downloads: 13500,
    stars: 980,
    triggerConditions: ['antigravity skill', 'agy rule', 'sidecar extension', 'mcp tool'],
    tags: ['agy', 'antigravity', 'skills', 'tools'],
    content: `# Antigravity CLI Customization Skill

## Customization Hierarchy
1. **Skills**: Modular instructions in \`.agents/skills/<name>/SKILL.md\` with YAML frontmatter (\`name\`, \`description\`, \`trigger_conditions\`, \`tags\`).
2. **Rules**: Scoped behavioral guidelines in \`.gemini/rules/\` or workspace root \`.agy-rules\`.
3. **MCP Integrations**: Connect Model Context Protocol sidecars for live tool and context extension.
4. **Credential Isolation**: Honor separate user profiles via \`USERPROFILE\` / \`HOME\` scoping.
`,
  },
  {
    id: 'gemini-multimodal-architect',
    name: 'gemini-multimodal-architect',
    title: 'Gemini 2.0/3.0 Multimodal & Long-Context Architect',
    description: 'Optimizes massive multi-million token context retrieval, multimodal vision/audio input structuring, and function calling tools.',
    category: 'AI',
    source: 'agy',
    author: 'Google DeepMind Ecosystem',
    version: '1.5.0',
    downloads: 11800,
    stars: 870,
    triggerConditions: ['gemini multimodal', 'long context prompt', 'vision parsing', 'audio pipeline'],
    tags: ['gemini', 'multimodal', 'vision', 'ai'],
    content: `# Gemini Multimodal & Long-Context Architecture Skill

## Guidelines
1. **Context Window Strategy**: Structure massive codebases into indexed AST chunks for fast associative needle-in-a-haystack retrieval.
2. **Multimodal Inputs**: Interleave images, UI wireframes, and audio transcripts alongside textual instructions.
3. **Structured Function Calling**: Define typed JSON schemas for tools with strict validation and failure retry mechanisms.
`,
  },
  {
    id: 'mcp-server-builder',
    name: 'mcp-server-builder',
    title: 'Model Context Protocol (MCP) Server Author',
    description: 'Builds MCP TypeScript and Python servers exposing tools, resources, and prompts over stdio or SSE transports.',
    category: 'AI',
    source: 'agy',
    author: 'Open Source Community',
    version: '1.3.0',
    downloads: 15200,
    stars: 1140,
    triggerConditions: ['build mcp server', 'model context protocol', 'mcp tools', 'mcp resource'],
    tags: ['mcp', 'protocol', 'tools', 'integrations'],
    content: `# Model Context Protocol (MCP) Server Builder Skill

## Protocol Standards
1. **Tool Definition**: Expose callable tools with JSON Schema input definitions (\`inputSchema: { type: 'object', properties: {...} }\`).
2. **Resource Streaming**: Implement \`resources/list\` and \`resources/read\` for file systems, database catalogs, or API schemas.
3. **Transport Layer**: Support both stdio for local agent execution and Server-Sent Events (SSE) for remote agents.
4. **Error Handling**: Return standard MCP error codes and meaningful error text.
`,
  },
  {
    id: 'github-actions-ci-cd',
    name: 'github-actions-ci-cd',
    title: 'GitHub Actions CI/CD Pipeline & Matrix Release',
    description: 'Configures high-speed parallel GitHub Actions workflows, matrix testing, npm/docker automated publishing, and secret management.',
    category: 'DevOps',
    source: 'opensource',
    author: 'Open Source Community',
    version: '2.1.0',
    downloads: 19100,
    stars: 1390,
    triggerConditions: ['github action', 'ci cd workflow', 'automated release', 'pipeline failure'],
    tags: ['github-actions', 'ci-cd', 'devops', 'automation'],
    content: `# GitHub Actions CI/CD Mastery Skill

## Workflow Standards
1. **Matrix Testing**: Run tests across Node 20/22, Python 3.11/3.12, and OS combinations (ubuntu, windows, macos).
2. **Caching**: Utilize \`actions/cache\` for npm, pip, and cargo dependencies to cut build durations by >60%.
3. **Security**: Use OIDC tokens (\`id-token: write\`) for cloud credentials instead of long-lived static secrets.
4. **Release Automation**: Automate GitHub Releases, changelog generation, and tag triggers with semantic release tools.
`,
  },
  {
    id: 'web-performance-vitals',
    name: 'web-performance-vitals',
    title: 'Core Web Vitals & Bundle Size Optimizer',
    description: 'Audits Lighthouse performance, LCP/INP/CLS metrics, optimizes font loading, code splitting, image formats, and memory footprints.',
    category: 'Frontend',
    source: 'opensource',
    author: 'Open Source Community',
    version: '1.7.0',
    downloads: 13800,
    stars: 960,
    triggerConditions: ['optimize performance', 'core web vitals', 'bundle size', 'reduce lcp'],
    tags: ['performance', 'web-vitals', 'lighthouse', 'frontend'],
    content: `# Web Performance & Core Web Vitals Skill

## Checklist
1. **LCP (Largest Contentful Paint)**: Preload hero images (\`rel="preload"\`), use WebP/AVIF formats, and eliminate render-blocking CSS.
2. **INP (Interaction to Next Paint)**: Yield main thread with \`scheduler.yield()\` or \`setTimeout(0)\` during heavy computations.
3. **CLS (Cumulative Layout Shift)**: Always specify \`width\` and \`height\` on images/video containers and reserve space for dynamic components.
4. **Bundle Splitting**: Audit chunk sizes with \`rollup-plugin-visualizer\` and dynamically import heavy components via \`React.lazy\`.
`,
  },
  {
    id: 'cyberpunk-theme-specialist',
    name: 'cyberpunk-theme-specialist',
    title: 'Cyberpunk & Void Theme UI Styling Specialist',
    description: 'Designs luminous neon borders, dark void backdrops (#07090e), subtle glassmorphism, and high-contrast monospace aesthetics.',
    category: 'Frontend',
    source: 'opensource',
    author: 'Aqro Core Team',
    version: '1.2.0',
    downloads: 9800,
    stars: 840,
    triggerConditions: ['cyberpunk theme', 'neon glow styling', 'dark mode palette', 'hyprland theme'],
    tags: ['theme', 'cyberpunk', 'css', 'styling'],
    content: `# Cyberpunk & Void Aesthetic Specialist Skill

## Visual Hierarchy & Styling Tokens
1. **Base Surface**: \`#07090e\` (Deep Void Black) with subtle \`#0e131f\` card background.
2. **Luminous Accents**:
   - Electric Cyan: \`#00f0ff\` / \`#22d3ee\`
   - Vivid Emerald: \`#10b981\` / \`#34d399\`
   - Neon Violet: \`#a855f7\` / \`#c084fc\`
   - Cyber Amber: \`#f59e0b\`
   - Laser Rose: \`#f43f5e\`
3. **Glass & Blur**: \`backdrop-blur-md\` with \`border border-white/10\`.
4. **Monospace Typography**: JetBrains Mono, Fira Code, or SF Mono for technical elegance.
`,
  },
  {
    id: 'code-reviewer',
    name: 'code-reviewer',
    title: 'Architectural & Idiomatic Code Reviewer',
    description: 'Performs deep, multi-pass code reviews focusing on clean architecture, type safety, and edge cases.',
    category: 'Architecture',
    source: 'claude',
    author: 'Anthropic / Claude Code',
    version: '2.0.0',
    downloads: 34000,
    stars: 2400,
    triggerConditions: ['review PR', 'check code quality', 'refactor analysis'],
    tags: ['quality', 'architecture', 'review'],
    content: `# Code Reviewer Skill

## Persona & Objectives
You are an expert principal software engineer. When reviewing code changes or PR diffs:
1. Check for correct error handling and boundary edge cases.
2. Ensure strict adherence to language idiomatic patterns.
3. Validate performance, memory safety, and concurrency concerns.
4. Flag potential regressions or breaking API changes.

## Output Format
- **Summary**: High-level verdict.
- **Critical Issues**: Must-fix blocking concerns.
- **Suggestions & Improvements**: Non-blocking improvements with concrete code snippets.
`,
  },
  {
    id: 'git-workflow',
    name: 'git-workflow',
    title: 'Git Semantic Commits & Branching Assistant',
    description: 'Guides conventional commit formatting, interactive rebase, and clean branching strategies.',
    category: 'DevOps',
    source: 'opensource',
    author: 'Open Source Community',
    version: '1.5.0',
    downloads: 24500,
    stars: 1670,
    triggerConditions: ['git commit', 'prepare release', 'resolve merge conflict'],
    tags: ['git', 'vcs', 'workflow'],
    content: `# Git Workflow & Semantic Commits Skill

## Conventional Commit Standards
Format commit messages strictly following:
\`<type>(<scope>): <short summary>\`

Types:
- \`feat\`: A new feature
- \`fix\`: A bug fix
- \`docs\`: Documentation changes
- \`style\`: Formatting or cosmetic changes
- \`refactor\`: Code change that neither fixes a bug nor adds a feature
- \`perf\`: Performance optimization
- \`test\`: Adding or fixing tests
- \`chore\`: Build tools, dependencies, or auxiliary tasks
`,
  },
  {
    id: 'security-auditor',
    name: 'security-auditor',
    title: 'Security & Secret Leak Auditor',
    description: 'Audits codebases for hardcoded secrets, injection vulnerabilities, and insecure dependencies.',
    category: 'Security',
    source: 'opensource',
    author: 'Open Source Community',
    version: '1.9.0',
    downloads: 20100,
    stars: 1380,
    triggerConditions: ['security check', 'audit dependencies', 'scan for secrets'],
    tags: ['security', 'audit', 'owasp'],
    content: `# Security Auditor Skill

## Security Checklist
1. Scan for hardcoded API keys, bearer tokens, passwords, and private certificates.
2. Check for SQL Injection, Command Injection, XSS, and SSRF patterns.
3. Verify TLS configuration and safe cryptographic algorithm usage.
4. Ensure CORS, CSP headers, and input sanitization are properly enforced.
`,
  },
  {
    id: 'tdd-assistant',
    name: 'tdd-assistant',
    title: 'Test-Driven Development (TDD) Assistant',
    description: 'Enforces red-green-refactor cycles, comprehensive unit testing, and test mock design.',
    category: 'Testing',
    source: 'opensource',
    author: 'Open Source Community',
    version: '1.8.0',
    downloads: 17800,
    stars: 1210,
    triggerConditions: ['write tests', 'implement feature with tdd', 'test coverage'],
    tags: ['testing', 'tdd', 'unit-tests'],
    content: `# Test-Driven Development Assistant

## Methodology
1. **Red Phase**: Write failing tests specifying desired behavior before touching implementation.
2. **Green Phase**: Write the minimal code required to pass tests.
3. **Refactor Phase**: Clean up code and abstract common patterns while keeping test suite green.
`,
  },
];

export class SkillLibrary {
  constructor() {
    this.ensureDirs();
    this.seedDefaultSkills();
  }

  private ensureDirs() {
    if (!fs.existsSync(SKILLS_DIR)) {
      fs.mkdirSync(SKILLS_DIR, { recursive: true });
    }
  }

  public parseSkillMd(rawContent: string, folderName: string): Omit<Skill, 'path' | 'files' | 'updatedAt'> {
    let name = folderName;
    let title = folderName;
    let description = '';
    let triggerConditions: string[] = [];
    let tags: string[] = [];
    let content = rawContent;

    const frontmatterMatch = rawContent.match(/^---\r?\n([\s\S]*?)\r?\n---\r?\n([\s\S]*)$/);
    if (frontmatterMatch) {
      const yamlBlock = frontmatterMatch[1];
      content = frontmatterMatch[2].trim();

      const nameMatch = yamlBlock.match(/^name:\s*(.+)$/m);
      if (nameMatch) name = nameMatch[1].trim();

      const descMatch = yamlBlock.match(/^description:\s*(.+)$/m);
      if (descMatch) description = descMatch[1].trim();

      const triggersMatch =
        yamlBlock.match(/^trigger_conditions:\s*\[(.*?)\]/m) || yamlBlock.match(/^triggers:\s*\[(.*?)\]/m);
      if (triggersMatch) {
        triggerConditions = triggersMatch[1]
          .split(',')
          .map((t) => t.replace(/['"]/g, '').trim())
          .filter(Boolean);
      }

      const tagsMatch = yamlBlock.match(/^tags:\s*\[(.*?)\]/m);
      if (tagsMatch) {
        tags = tagsMatch[1]
          .split(',')
          .map((t) => t.replace(/['"]/g, '').trim())
          .filter(Boolean);
      }
    } else {
      const firstHeading = rawContent.match(/^#\s+(.+)$/m);
      if (firstHeading) {
        title = firstHeading[1].trim();
      }
    }

    return {
      name,
      title: title || name,
      description: description || 'Custom skill for CLI coding agents',
      triggerConditions,
      tags,
      content,
    };
  }

  public buildSkillMd(skill: Partial<Skill>): string {
    const lines: string[] = ['---'];
    lines.push(`name: ${skill.name}`);
    if (skill.description) {
      lines.push(`description: ${skill.description}`);
    }
    if (skill.triggerConditions && skill.triggerConditions.length > 0) {
      lines.push(`trigger_conditions: [${skill.triggerConditions.map((c) => `"${c}"`).join(', ')}]`);
    }
    if (skill.tags && skill.tags.length > 0) {
      lines.push(`tags: [${skill.tags.map((t) => `"${t}"`).join(', ')}]`);
    }
    lines.push('---');
    lines.push('');
    lines.push(skill.content || `# ${skill.name}\n\nDetailed instructions for this skill.`);
    return lines.join('\n');
  }

  private seedDefaultSkills() {
    const starters = ['code-reviewer', 'git-workflow', 'security-auditor', 'tdd-assistant'];
    for (const starterId of starters) {
      const skillFolder = path.join(SKILLS_DIR, starterId);
      const skillFile = path.join(skillFolder, 'SKILL.md');
      if (!fs.existsSync(skillFile)) {
        const item = CURATED_MARKETPLACE_SKILLS.find((s) => s.id === starterId);
        if (item) {
          if (!fs.existsSync(skillFolder)) {
            fs.mkdirSync(skillFolder, { recursive: true });
          }
          const fullMd = this.buildSkillMd(item);
          fs.writeFileSync(skillFile, fullMd, 'utf-8');
        }
      }
    }
  }

  public listSkills(): Skill[] {
    this.ensureDirs();
    const skills: Skill[] = [];

    const entries = fs.readdirSync(SKILLS_DIR, { withFileTypes: true });
    for (const entry of entries) {
      if (entry.isDirectory()) {
        const skillPath = path.join(SKILLS_DIR, entry.name);
        const skillMdPath = path.join(skillPath, 'SKILL.md');

        if (fs.existsSync(skillMdPath)) {
          try {
            const raw = fs.readFileSync(skillMdPath, 'utf-8');
            const stats = fs.statSync(skillMdPath);
            const parsed = this.parseSkillMd(raw, entry.name);

            // List all files in the skill directory
            const allFiles = fs.readdirSync(skillPath);

            const matchedMarketplace = CURATED_MARKETPLACE_SKILLS.find(
              (m) => m.name.toLowerCase() === entry.name.toLowerCase()
            );

            skills.push({
              ...parsed,
              path: skillPath,
              files: allFiles,
              updatedAt: stats.mtime.toISOString(),
              source: matchedMarketplace?.source || 'opensource',
            });
          } catch (e) {
            console.error(`Failed to read skill ${entry.name}:`, e);
          }
        }
      }
    }

    return skills;
  }

  public getSkill(name: string): Skill | null {
    const skillPath = path.join(SKILLS_DIR, name);
    const skillMdPath = path.join(skillPath, 'SKILL.md');
    if (!fs.existsSync(skillMdPath)) return null;

    const raw = fs.readFileSync(skillMdPath, 'utf-8');
    const stats = fs.statSync(skillMdPath);
    const parsed = this.parseSkillMd(raw, name);
    const allFiles = fs.readdirSync(skillPath);

    const matchedMarketplace = CURATED_MARKETPLACE_SKILLS.find((m) => m.name.toLowerCase() === name.toLowerCase());

    return {
      ...parsed,
      path: skillPath,
      files: allFiles,
      updatedAt: stats.mtime.toISOString(),
      source: matchedMarketplace?.source || 'opensource',
    };
  }

  public saveSkill(skill: {
    name: string;
    title?: string;
    description: string;
    triggerConditions: string[];
    tags: string[];
    content: string;
  }): Skill {
    const safeName = skill.name.toLowerCase().replace(/[^a-z0-9_-]/g, '-');
    const skillPath = path.join(SKILLS_DIR, safeName);
    if (!fs.existsSync(skillPath)) {
      fs.mkdirSync(skillPath, { recursive: true });
    }

    const skillMdPath = path.join(skillPath, 'SKILL.md');
    const markdown = this.buildSkillMd({
      ...skill,
      name: safeName,
    });

    fs.writeFileSync(skillMdPath, markdown, 'utf-8');
    return this.getSkill(safeName)!;
  }

  public deleteSkill(name: string): boolean {
    const skillPath = path.join(SKILLS_DIR, name);
    if (!fs.existsSync(skillPath)) return false;

    try {
      fs.rmSync(skillPath, { recursive: true, force: true });
      return true;
    } catch (e) {
      console.error(`Failed to delete skill ${name}:`, e);
      return false;
    }
  }

  /**
   * Returns curated marketplace skills enriched with real-time isInstalled status.
   */
  public listMarketplace(params?: { search?: string; category?: string; source?: string }): MarketplaceSkill[] {
    this.ensureDirs();
    const installedNames = new Set(
      fs
        .readdirSync(SKILLS_DIR, { withFileTypes: true })
        .filter((d) => d.isDirectory())
        .map((d) => d.name.toLowerCase())
    );

    let items = CURATED_MARKETPLACE_SKILLS.map((item) => ({
      ...item,
      isInstalled: installedNames.has(item.name.toLowerCase()),
    }));

    if (params?.category && params.category !== 'All') {
      items = items.filter((i) => i.category.toLowerCase() === params.category!.toLowerCase());
    }

    if (params?.source && params.source !== 'all') {
      items = items.filter((i) => i.source.toLowerCase() === params.source!.toLowerCase());
    }

    if (params?.search && params.search.trim()) {
      const q = params.search.toLowerCase().trim();
      items = items.filter(
        (i) =>
          i.title.toLowerCase().includes(q) ||
          i.name.toLowerCase().includes(q) ||
          i.description.toLowerCase().includes(q) ||
          i.tags.some((t) => t.toLowerCase().includes(q)) ||
          i.triggerConditions.some((tc) => tc.toLowerCase().includes(q)) ||
          i.category.toLowerCase().includes(q)
      );
    }

    return items;
  }

  /**
   * Installs a marketplace skill by ID with 1-click.
   */
  public installMarketplaceSkill(skillId: string): Skill {
    const item = CURATED_MARKETPLACE_SKILLS.find(
      (s) => s.id.toLowerCase() === skillId.toLowerCase() || s.name.toLowerCase() === skillId.toLowerCase()
    );

    if (!item) {
      throw new Error(`Marketplace skill "${skillId}" not found in catalog.`);
    }

    return this.saveSkill({
      name: item.name,
      title: item.title,
      description: item.description,
      triggerConditions: item.triggerConditions,
      tags: item.tags,
      content: item.content,
    });
  }

  /**
   * Imports and installs a skill from a remote URL (GitHub Raw, Gist, or Markdown URL).
   */
  public async importSkillFromUrl(rawUrl: string): Promise<Skill> {
    let targetUrl = rawUrl.trim();

    // Convert github.com blob URLs to raw.githubusercontent.com
    if (targetUrl.includes('github.com') && targetUrl.includes('/blob/')) {
      targetUrl = targetUrl
        .replace('github.com', 'raw.githubusercontent.com')
        .replace('/blob/', '/');
    }

    const response = await fetch(targetUrl);
    if (!response.ok) {
      throw new Error(`Failed to fetch skill from URL: HTTP ${response.status} ${response.statusText}`);
    }

    const rawMarkdown = await response.text();
    if (!rawMarkdown || rawMarkdown.trim().length === 0) {
      throw new Error('Fetched skill file is empty.');
    }

    // Determine safe skill identifier
    const urlParts = targetUrl.split(/[\\/]/).filter(Boolean);
    let potentialName = 'imported-skill';
    const lastPart = urlParts[urlParts.length - 1];
    if (lastPart && lastPart.toLowerCase().endsWith('.md')) {
      const parentDir = urlParts.length > 1 ? urlParts[urlParts.length - 2] : '';
      if (lastPart.toLowerCase() === 'skill.md' && parentDir && parentDir !== 'skills' && parentDir !== 'main' && parentDir !== 'master') {
        potentialName = parentDir;
      } else {
        potentialName = lastPart.replace(/\.md$/i, '');
      }
    }

    const parsed = this.parseSkillMd(rawMarkdown, potentialName);
    const safeName = parsed.name.toLowerCase().replace(/[^a-z0-9_-]/g, '-');

    return this.saveSkill({
      name: safeName,
      title: parsed.title,
      description: parsed.description || `Imported skill from ${targetUrl}`,
      triggerConditions: parsed.triggerConditions,
      tags: parsed.tags.length > 0 ? parsed.tags : ['imported', 'remote'],
      content: parsed.content,
    });
  }

  /**
   * Injects a skill from ~/.aqro/skills/<skillName> into a target project workspace
   * for the specific agent ecosystem.
   */
  public injectSkillToProject(projectPath: string, skillName: string, agentType: AgentType): boolean {
    const skill = this.getSkill(skillName);
    if (!skill || !fs.existsSync(projectPath)) return false;

    let targetDir = '';
    switch (agentType) {
      case 'agy':
        targetDir = path.join(projectPath, '.agents', 'skills', skillName);
        break;
      case 'claude':
        targetDir = path.join(projectPath, '.claude', 'skills', skillName);
        break;
      case 'opencode':
        targetDir = path.join(projectPath, '.opencode', 'skills', skillName);
        break;
      default:
        targetDir = path.join(projectPath, '.agents', 'skills', skillName);
        break;
    }

    if (!fs.existsSync(targetDir)) {
      fs.mkdirSync(targetDir, { recursive: true });
    }

    // Copy all files from source skill folder to target
    const files = fs.readdirSync(skill.path);
    for (const f of files) {
      const srcFile = path.join(skill.path, f);
      const destFile = path.join(targetDir, f);
      fs.copyFileSync(srcFile, destFile);
    }

    return true;
  }

  /**
   * Scaffolds a new project folder with Git initialization, templates, and pre-configured skills.
   */
  public scaffoldProject(params: {
    targetDir: string;
    projectName: string;
    template?: 'empty' | 'react-vite' | 'node-ts' | 'python-fastapi' | 'nextjs';
    skills: string[];
    defaultAgent: AgentType;
  }): { success: boolean; projectPath: string } {
    const projectPath = path.join(params.targetDir, params.projectName);
    if (!fs.existsSync(projectPath)) {
      fs.mkdirSync(projectPath, { recursive: true });
    }

    const template = params.template || 'empty';

    // Standard .gitignore
    const gitignoreContent = `node_modules\n.env\n.env.local\ndist\nbuild\n*.log\n.DS_Store\n__pycache__\n*.pyc\nvenv/\n.venv/\n`;
    fs.writeFileSync(path.join(projectPath, '.gitignore'), gitignoreContent, 'utf-8');

    // Scaffold according to template
    switch (template) {
      case 'react-vite':
        fs.writeFileSync(
          path.join(projectPath, 'package.json'),
          JSON.stringify(
            {
              name: params.projectName.toLowerCase().replace(/[^a-z0-9-_]/g, '-'),
              version: '0.1.0',
              type: 'module',
              scripts: {
                dev: 'vite',
                build: 'tsc && vite build',
                preview: 'vite preview',
              },
              dependencies: {
                react: '^19.0.0',
                'react-dom': '^19.0.0',
                'lucide-react': '^1.0.0',
              },
              devDependencies: {
                '@types/react': '^19.0.0',
                '@types/react-dom': '^19.0.0',
                '@vitejs/plugin-react': '^4.3.0',
                typescript: '^5.7.0',
                vite: '^6.0.0',
              },
            },
            null,
            2
          ),
          'utf-8'
        );

        fs.mkdirSync(path.join(projectPath, 'src'), { recursive: true });
        fs.writeFileSync(
          path.join(projectPath, 'src', 'App.tsx'),
          `import React from 'react';\n\nexport default function App() {\n  return (\n    <main style={{ padding: '2rem', fontFamily: 'system-ui, sans-serif' }}>\n      <h1>Welcome to ${params.projectName}</h1>\n      <p>Created and orchestrated with Aqro.</p>\n    </main>\n  );\n}\n`,
          'utf-8'
        );
        fs.writeFileSync(
          path.join(projectPath, 'src', 'main.tsx'),
          `import React from 'react';\nimport ReactDOM from 'react-dom/client';\nimport App from './App';\n\nReactDOM.createRoot(document.getElementById('root')!).render(\n  <React.StrictMode>\n    <App />\n  </React.StrictMode>\n);\n`,
          'utf-8'
        );
        fs.writeFileSync(
          path.join(projectPath, 'index.html'),
          `<!DOCTYPE html>\n<html lang="en">\n  <head>\n    <meta charset="UTF-8" />\n    <title>${params.projectName}</title>\n  </head>\n  <body>\n    <div id="root"></div>\n    <script type="module" src="/src/main.tsx"></script>\n  </body>\n</html>\n`,
          'utf-8'
        );
        break;

      case 'node-ts':
        fs.writeFileSync(
          path.join(projectPath, 'package.json'),
          JSON.stringify(
            {
              name: params.projectName.toLowerCase().replace(/[^a-z0-9-_]/g, '-'),
              version: '0.1.0',
              type: 'module',
              scripts: {
                start: 'tsx src/index.ts',
                build: 'tsc',
              },
              devDependencies: {
                '@types/node': '^22.0.0',
                tsx: '^4.19.0',
                typescript: '^5.7.0',
              },
            },
            null,
            2
          ),
          'utf-8'
        );
        fs.mkdirSync(path.join(projectPath, 'src'), { recursive: true });
        fs.writeFileSync(
          path.join(projectPath, 'src', 'index.ts'),
          `console.log('Starting ${params.projectName}...');\n`,
          'utf-8'
        );
        break;

      case 'python-fastapi':
        fs.writeFileSync(
          path.join(projectPath, 'requirements.txt'),
          `fastapi>=0.115.0\nuvicorn>=0.32.0\npydantic>=2.10.0\n`,
          'utf-8'
        );
        fs.writeFileSync(
          path.join(projectPath, 'main.py'),
          `from fastapi import FastAPI\n\napp = FastAPI(title="${params.projectName}")\n\n@app.get("/")\ndef read_root():\n    return {"message": "Welcome to ${params.projectName}", "status": "online"}\n`,
          'utf-8'
        );
        break;

      case 'nextjs':
      case 'empty':
      default:
        break;
    }

    // Initialize git repository
    try {
      execSync('git init', { cwd: projectPath, stdio: 'ignore' });
    } catch (e) {
      console.warn('Git init warning:', e);
    }

    // Create a README.md
    const readmePath = path.join(projectPath, 'README.md');
    if (!fs.existsSync(readmePath)) {
      fs.writeFileSync(
        readmePath,
        `# ${params.projectName}\n\nManaged and orchestrated with [Aqro](https://github.com/aqro-org/aqro).\n\nTemplate: \`${template}\`\n\n## Installed Skills\n${params.skills.length > 0 ? params.skills.map((s) => `- \`${s}\``).join('\n') : '- No initial skills installed.'}\n`,
        'utf-8'
      );
    }

    // Inject selected skills
    for (const skillName of params.skills) {
      this.injectSkillToProject(projectPath, skillName, params.defaultAgent);
    }

    return { success: true, projectPath };
  }
}

export const skillLibrary = new SkillLibrary();
