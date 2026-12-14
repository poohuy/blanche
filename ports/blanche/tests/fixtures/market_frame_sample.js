(() => {
    const feed = document.getElementById("feed");
    feed.replaceChildren();
    const fragment = document.createDocumentFragment();
    for (let i = 0; i < 200; i++) {
        const card = document.createElement("div");
        card.className = i % 4 ? "product" : "sponsored-slot verified-ad";
        card.textContent = String(i);
        fragment.appendChild(card);
    }
    feed.appendChild(fragment);
    let previous;
    const intervals = [];
    function frame(timestamp) {
        if (previous !== undefined) intervals.push(timestamp - previous);
        previous = timestamp;
        scrollTo(0, 1350 + intervals.length * 48);
        if (intervals.length < 32) {
            requestAnimationFrame(frame);
            return;
        }
        intervals.sort((a,b) => a - b);
        const visible = feed.firstElementChild.getClientRects().length > 0;
        document.title = JSON.stringify([intervals.length, intervals[15], intervals[30], visible]);
    }
    document.title = "";
    requestAnimationFrame(frame);
    return true;
})()
