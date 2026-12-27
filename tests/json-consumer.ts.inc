for (const transport of [http(`${origin}/rpc`), ws(`${origin}/rpc`), multi(`${origin}/rpc`)]) {
    const api = build_client<QubitServer>(transport);
    const value = await api.json_echo.query({ x: [[large, -large, 7]] });
    const echoed = await api.json_echo.query(value, with_signal(new AbortController().signal));
    if (!echoed || typeof echoed !== "object" || Array.isArray(echoed) || !Array.isArray(echoed.x)
        || !Array.isArray(echoed.x[0]) || echoed.x[0][0] !== large || echoed.x[0][1] !== -large || echoed.x[0][2] !== 7)
        throw new Error("wrong recursive JSON echo");
    if ("close" in transport) transport.close();
}
if (false) {
    // @ts-expect-error Tagged JSON numbers cannot be bigint.
    await plain.json_echo.query({ x: [large] });
}
