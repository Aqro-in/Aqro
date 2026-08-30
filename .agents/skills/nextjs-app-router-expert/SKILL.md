---
name: nextjs-app-router-expert
description: Enforces cutting-edge Next.js App Router idioms, Server Actions, partial prerendering (PPR), metadata SEO, and streaming UI.
trigger_conditions: ["nextjs app router", "server actions", "rsc", "next 15"]
tags: ["nextjs", "react", "frontend", "ssr", "typescript"]
---

# Next.js 15 App Router & RSC Skill

## Core Principles
1. **Server-First Architecture**: Keep components Server Components by default; only add `'use client'` at leaf nodes requiring interactivity or browser APIs.
2. **Data Fetching**: Colocate data fetching directly in Server Components using `fetch()` caching or direct DB queries with Suspense streaming boundaries.
3. **Server Actions & Mutations**: Use React 19 / Next.js 15 Server Actions with `useActionState`, `useFormStatus`, and optimistic UI updates (`useOptimistic`).
4. **Caching & Revalidation**: Use `revalidatePath` and `revalidateTag` explicitly over time-based revalidation where possible.
