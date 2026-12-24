import { Component, type ReactNode } from "react";
import { Button } from ".";

/** Holds a fault of one page inside that page, so that the rest of the window stays usable. */
export class Safe extends Component<{ place: string; children: ReactNode }, { fault: Error | null }> {
  state = { fault: null as Error | null };
  static getDerivedStateFromError(fault: Error) {
    return { fault };
  }
  componentDidUpdate(before: { place: string }) {
    if (before.place !== this.props.place && this.state.fault) this.setState({ fault: null });
  }
  render() {
    if (!this.state.fault) return this.props.children;
    return (
      <main role="alert" className="grid flex-1 place-items-center p-6">
        <div className="flex max-w-lg flex-col gap-3">
          <h1 className="text-lg">This page made a mistake</h1>
          <p className="text-sm text-soft">Nothing is lost, and work that is running goes on. Try the page again. If it happens every time, please report the text below.</p>
          <pre className="max-h-40 overflow-auto rounded-lg bg-sunken p-3 text-[0.78rem] whitespace-pre-wrap">{this.state.fault.message}</pre>
          <div className="flex gap-2">
            <Button kind="main" onClick={() => this.setState({ fault: null })}>
              Try again
            </Button>
            <Button onClick={() => location.reload()}>Load the window again</Button>
          </div>
        </div>
      </main>
    );
  }
}
