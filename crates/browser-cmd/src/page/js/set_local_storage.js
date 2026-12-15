function (entries) {
    for (const { name, value } of entries) localStorage.setItem(name, value);
    return location.origin;
}
