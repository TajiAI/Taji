// The renderer contract (docs/plugins/layer.md): a layer turns served rows into data-space shapes; the host draws them.
import { checkShapes, type Columns, type Input, type Shapes } from "./contract";

export * from "./contract";
export * from "./rows";
export * from "./tip";
export { useTipHold } from "./hold";
export { type ShaderModule, shadeInputs, styleInputs } from "./shade";
export { BUDGET_MS, STRIKES, WINDOW, fresh, judge, type Judge } from "./budget";
export { frameBuilder } from "./frame";
export { onPhone, pluginUrl } from "../state/wire";

export function defineLayer<R>(l: { build(i: Input<R>): Shapes }): typeof l {
  return {
    build(i) {
      const shapes = l.build(i);
      checkShapes(shapes, i.rows as Columns<unknown>);
      return shapes;
    },
  };
}
