/** Each provider `answer` names: economic's `providers`, else its `provider`, the JSON text of a list by item where several joined. */
export function servedBy(answer: { provider?: string | null; providers?: string[] } | undefined): (string | null | undefined)[] {
  if (!answer) return [];
  if (answer.providers) return answer.providers;
  return answer.provider?.startsWith("{") ? Object.values(JSON.parse(answer.provider) as Record<string, string | string[] | null>).flat() : [answer.provider];
}
