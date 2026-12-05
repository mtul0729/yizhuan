import { afterEach, describe, expect, it } from 'bun:test';
import { currentSearchProfile } from '../web/searchProfile';

const originalWindow = (globalThis as { window?: unknown }).window;

afterEach(() => {
  if (originalWindow === undefined) {
    delete (globalThis as { window?: unknown }).window;
  } else {
    (globalThis as { window?: unknown }).window = originalWindow;
  }
});

function stubWindow(matches: boolean): void {
  (globalThis as { window?: unknown }).window = {
    matchMedia: () => ({ matches }),
  };
}

describe('currentSearchProfile', () => {
  it('窄屏返回 mobile', () => {
    stubWindow(true);
    expect(currentSearchProfile()).toBe('mobile');
  });

  it('宽屏返回 desktop', () => {
    stubWindow(false);
    expect(currentSearchProfile()).toBe('desktop');
  });

  it('无 window 时回退 desktop', () => {
    delete (globalThis as { window?: unknown }).window;
    expect(currentSearchProfile()).toBe('desktop');
  });
});
