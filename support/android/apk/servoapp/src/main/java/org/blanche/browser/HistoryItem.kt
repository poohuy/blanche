package org.blanche.browser

sealed interface HistoryItem

class HistoryHeaderItem(val headerText: String) : HistoryItem

class HistoryEntryItem(val entry: HistoryEntry) : HistoryItem
