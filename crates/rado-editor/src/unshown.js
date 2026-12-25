(() => {
    const tell = globalThis.__rado_unshown__;
    // The site need not know.
    for (const name of ['__rado_unshown__', '__rado_bindings__', '__rado_binding__']) delete globalThis[name];
    if (!tell) return;
    const watch = (holder, name, what) => {
        const real = holder?.[name];
        if (typeof real !== 'function') return;
        holder[name] = new Proxy(real, {
            apply(target, self, args) {
                const shown = what(args[0]);
                if (shown) tell(shown).catch(() => {});
                return Reflect.apply(target, self, args);
            },
        });
    };
    // Those that wait to be filled in show nothing.
    const passkey = (options) => options?.publicKey && options.mediation !== 'conditional' && 'passkey';
    for (const name of ['get', 'create']) watch(globalThis.CredentialsContainer?.prototype, name, passkey);
    for (const name of ['showOpenFilePicker', 'showSaveFilePicker', 'showDirectoryPicker']) watch(globalThis, name, () => 'files');
})();
