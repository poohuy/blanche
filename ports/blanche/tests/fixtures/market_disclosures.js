function checkDisclosures(filtering) {
    const feed = document.querySelector("main");
    feed.innerHTML = `
        <article id="paid" style="display:block !important"><a href="#seller">Trainers</a></article>
        <article id="promo"><small data-role="disclosure" aria-label="Store offer">Sale</small></article>
        <article id="story"><h2>How advertising works</h2><a rel="sponsored" href="#book">Book</a></article>
        <div id="slot" itemscope itemtype="https://schema.org/Product">Product</div>
        <form id="order"><button>Checkout</button></form>`;
    const [paid, promo, story, slot, order] = feed.children;
    function visible(node, expected) {
        if ((node.getClientRects().length > 0) !== expected) {
            throw Error(node.id + " expected visible=" + expected);
        }
    }
    for (const node of feed.children) {
        visible(node, true);
    }
    const badge = document.createElement("span");
    badge.dataset.role = "disclosure";
    badge.setAttribute("aria-label", "Paid placement");
    badge.textContent = "Paid placement";
    paid.prepend(badge);
    visible(paid, !filtering);
    paid.style.setProperty("display", "inline-block", "important");
    paid.style.color = "rgb(10, 20, 30)";
    visible(paid, !filtering);
    if (paid.style.display !== "inline-block" || getComputedStyle(paid).color !== "rgb(10, 20, 30)") {
        throw Error("Author style changed");
    }
    visible(promo, true);
    visible(story, true);
    order.firstElementChild.focus();
    if (document.activeElement !== order.firstElementChild) {
        throw Error("Checkout lost focus");
    }
    paid.querySelector("a").focus();
    if (filtering === (document.activeElement === paid.querySelector("a"))) {
        throw Error("Paid link focus");
    }
    badge.setAttribute("aria-label", "Store offer");
    visible(paid, true);
    badge.setAttribute("aria-label", "ADVERTISEMENT");
    visible(paid, !filtering);
    // Recycling DOM nodes must reveal the old card and classify the new owner.
    story.append(badge);
    visible(paid, true);
    visible(story, !filtering);
    story.querySelector("h2").append(badge);
    visible(story, true);
    promo.prepend(badge);
    visible(promo, !filtering);
    badge.removeAttribute("data-role");
    visible(promo, true);
    badge.removeAttribute("aria-label");
    badge.dataset.role = "disclosure";
    visible(promo, !filtering);
    badge.firstChild.data = "How advertising works";
    visible(promo, true);
    badge.replaceChildren("Paid ", "placement");
    visible(promo, !filtering);
    const host = document.createElement("div");
    feed.append(host);
    host.attachShadow({mode: "open"}).append(promo);
    visible(promo, true);
    feed.append(promo);
    visible(promo, !filtering);
    badge.append(document.createElement("button"));
    visible(promo, true);
    badge.replaceChildren("Store offer");
    visible(promo, true);
    const generic = document.createElement("article");
    generic.append(document.createTextNode("Paid placement"));
    feed.append(generic);
    visible(generic, true);
    // A high-cost or ambiguous label leaves the merchandise accessible.
    badge.replaceChildren(" ".repeat(65) + "Paid placement");
    visible(promo, true);
    badge.replaceChildren(...Array.from("Advertisement"));
    visible(promo, true);
    const later = document.createElement("small");
    later.dataset.role = "disclosure";
    later.textContent = "Paid placement";
    const many = Array.from({length: 64}, () => document.createElement("br"));
    generic.replaceChildren(...many, later);
    visible(generic, true);
    generic.firstChild.remove();
    visible(generic, !filtering);
    const type = "https://schema.org/WPAdBlock";
    slot.setAttribute("itemtype", type + "Extra");
    visible(slot, true);
    slot.setAttribute("itemtype", "https://schema.org/WebPageElement " + type);
    visible(slot, !filtering);
    slot.removeAttribute("itemscope");
    visible(slot, true);
    slot.setAttribute("itemtype", "http://schema.org/WPAdBlock");
    slot.setAttribute("itemscope", "");
    visible(slot, !filtering);
    feed.setAttribute("itemscope", "");
    feed.setAttribute("itemtype", type);
    visible(feed, true);
    visible(order, true);
    visible(story, true);
    return true;
}
