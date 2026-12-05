/** 搜索性能档位：与样式表的 700px 移动端断点保持一致。 */
export type SearchProfile = 'desktop' | 'mobile';

export function currentSearchProfile(): SearchProfile {
  if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') {
    return 'desktop';
  }
  return window.matchMedia('(max-width: 700px)').matches ? 'mobile' : 'desktop';
}
