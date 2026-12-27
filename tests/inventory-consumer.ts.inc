
import { build_client, http } from "../../packages/client/dist/index.js";
declare const process: { argv: string[] };
const api = build_client<QubitServer>(http(process.argv[2]));
const result = await api.inventory.add.mutate({ lineItems: [{ inputCount: 3 }, { inputCount: 11 }] }, 4);
const totals: number[] = result.lineItems.map(item => item.totalCount);
if (totals.join(",") !== "7,15") throw new Error(`Unexpected totals: ${totals}`);

// Compile-time checks only. Neither the Rust field nor the output field is a request field.
if (false) {
    // @ts-expect-error
    await api.inventory.add.mutate({ lineItems: [{ count: 3 }] }, 4);
    // @ts-expect-error
    await api.inventory.add.mutate({ lineItems: [{ totalCount: 3 }] }, 4);
    // @ts-expect-error
    result.lineItems[0].inputCount;
}
