// The job service's contract in TypeScript (docs/api.md, "The client"): the types openapi-typescript generates
// from docs/openapi.json, and a client over them that carries the token on every call.

import createClient, { type Client } from "openapi-fetch";

import type { components, operations, paths } from "./openapi";

export type { components, operations, paths };

/** The fetch a client asks: one request, one answer. `globalThis.fetch` is one. */
export type JobFetch = (input: Request) => Promise<Response>;

type Schemas = components["schemas"];

export type Item = Schemas["Item"];
export type ItemState = Schemas["ItemState"];
export type ItemHold = Schemas["ItemHold"];
export type NoticesOff = Schemas["NoticesOff"];
export type LabelValues = Schemas["LabelValues"];
export type Note = Schemas["Note"];
export type Report = Schemas["Report"];
export type Queue = Schemas["Queue"];
export type Lease = Schemas["Lease"];
export type Question = Schemas["Question"];
export type Reply = Schemas["Reply"];
export type Subscription = Schemas["Subscription"];
export type ScopeHolding = Schemas["ScopeHolding"];
export type Event = Schemas["Event"];
export type ErrorBody = Schemas["Error"];

/** The header naming the account of the person a call is made for (docs/api.md, "Access"). */
export const ACTING_HEADER = "Acting-Account";

/**
 * A client of the job service at `baseUrl`, sending `token` as its bearer token. Each call is a route of the
 * OpenAPI document, typed by it. With `actingAccount`, every call is made for the person of that account and
 * reaches only what the account service relates them to; without it, the calls are the platform's.
 */
export function jobClient(baseUrl: string, token: string, fetch?: JobFetch, actingAccount?: number): Client<paths> {
  const headers: Record<string, string> = { Authorization: `Bearer ${token}` };
  if (actingAccount !== undefined) {
    headers[ACTING_HEADER] = String(actingAccount);
  }
  return createClient<paths>({
    baseUrl,
    headers,
    ...(fetch ? { fetch } : {}),
  });
}
