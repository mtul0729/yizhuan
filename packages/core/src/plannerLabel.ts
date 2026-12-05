import type { CityLinkSource } from './types';

export const NO_DEPART = -1000000;

/** RAPTOR 多目标标签；pred 指向前驱标签，用于回溯完整行程。 */
export class Label {
  arr: number = 0;
  firstDep: number = NO_DEPART;
  trips: number = 0;
  pred: Label | null = null;
  trainId: number = -1;
  boardIdx: number = -1;
  alightIdx: number = -1;
  dayOffset: number = 0;
  cityFrom: number = -1;
  cityTo: number = -1;
  cityMinutes: number = 0;
  citySource: CityLinkSource | null = null;
  fromStart: boolean = false;
  hsLegs: number = 0;
}

export type Rounds = Array<Array<Label[] | undefined>>;

export interface Frontier {
  originId: number;
  rounds: Rounds;
  /**
   * 终点候选标签。按“该站就是终点”的时间窗语义剪枝，不做中间站
   * `maxLabels` 截断；与 `rounds` 分开保存，避免不同目的站各自展开。
   */
  terminalRounds?: Rounds;
}
