// The stack of open screens, kept in the browser's history. That way Android's back
// gesture, a browser's back button and the buttons on the page all do the same thing.

const HOME = ['home'];

export class Navigation {
  /** `show(stack, before)` draws the screens; the last entry is on top. */
  constructor(show, view = window) {
    this.show = show;
    this.history = view.history;
    this.stack = this.history.state?.stack ?? HOME;
    this.waiting = [];
    view.addEventListener('popstate', ({ state }) => {
      this.change(state?.stack ?? HOME);
      for (const done of this.waiting.splice(0)) done();
    });
  }

  get top() { return this.stack.at(-1); }

  change(stack) {
    const before = this.stack;
    this.stack = stack;
    this.show(stack, before);
  }

  push(name) {
    if (this.top === name) return;
    const stack = [...this.stack, name];
    this.history.pushState({ stack }, '');
    this.change(stack);
  }

  /** Swap the top screen, so that back skips the old one. */
  replace(name) {
    const stack = [...this.stack.slice(0, -1), name];
    this.history.replaceState({ stack }, '');
    this.change(stack);
  }

  /** Close the top screen. Resolves once it is closed. */
  back(steps = 1) {
    const count = Math.min(steps, this.stack.length - 1);
    if (count < 1) return Promise.resolve();
    return new Promise((done) => {
      this.waiting.push(done);
      this.history.go(-count);
    });
  }

  home() { return this.back(this.stack.length - 1); }
}
