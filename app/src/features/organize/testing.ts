/** Solo para pruebas: un `IntersectionObserver` que las pruebas controlan (jsdom no trae uno). */
export class FakeIntersectionObserver {
  static instances: FakeIntersectionObserver[] = [];
  readonly targets = new Set<Element>();

  constructor(private readonly callback: IntersectionObserverCallback) {
    FakeIntersectionObserver.instances.push(this);
  }

  observe(el: Element) {
    this.targets.add(el);
  }

  unobserve(el: Element) {
    this.targets.delete(el);
  }

  disconnect() {
    this.targets.clear();
  }

  /** Marca como visibles los observados (por orden de alta) que cumplan `pick`; el resto, no. */
  static emit(pick: (index: number) => boolean) {
    for (const o of FakeIntersectionObserver.instances) {
      const entries = [...o.targets].map((target, i) => ({ target, isIntersecting: pick(i) }));
      o.callback(entries as unknown as IntersectionObserverEntry[], o as unknown as IntersectionObserver);
    }
  }
}
