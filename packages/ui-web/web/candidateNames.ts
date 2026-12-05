/** 候选站/城市文本 → 请求候选数组；城市只有在服务端城市索引已载入时才展开。 */
export function splitCandidateNames(text: string): string[] {
  return (text || '')
    .split(/[,，;；\s]+/)
    .map((item) => item.trim())
    .filter((item) => item.length > 0);
}

export function candidatePayload(
  primary: string,
  city: string,
  text: string,
  cities: ReadonlyArray<{ name: string }>,
): string[] | undefined {
  const extras = splitCandidateNames(text);
  const cityKnown = Boolean(city) && cities.some((item) => item.name === city);
  if (extras.length === 0 && !cityKnown) return undefined;
  const head = cityKnown ? city : primary.trim();
  const names = [head, ...extras].filter((item) => item.length > 0);
  return Array.from(new Set(names));
}
