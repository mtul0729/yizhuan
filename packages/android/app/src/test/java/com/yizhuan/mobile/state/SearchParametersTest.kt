package com.yizhuan.mobile.state

import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Test

class SearchParametersTest {
    @Test
    fun optionsJsonUsesProductFieldNamesAndLists() {
        val json = JSONObject(
            SearchParameters(
                maxTransfers = 2,
                minTransferMinutes = 25,
                resultLimit = 80,
                allowedTypes = "GD",
                bannedTrainNumbers = "G1, D22",
                earliestDeparture = 420,
                latestDeparture = 1200,
                transferStations = "济南西、徐州东",
                mustPassStations = "南京南",
                restrictTransfersToStations = true,
                arrivalSameDay = true,
                excludeNoHardSeat = true,
                allowOvernightTransfer = true,
            ).optionsJson(),
        )

        assertEquals(2, json.getInt("maxTransfers"))
        assertEquals(25, json.getInt("minTransferMinutes"))
        assertEquals(80, json.getInt("resultLimit"))
        assertEquals(listOf("G", "D"), json.getJSONArray("allowedTypes").toStringList())
        assertEquals(
            listOf("G1", "D22"),
            json.getJSONArray("bannedTrainNumbers").toStringList(),
        )
        assertEquals(
            listOf("济南西", "徐州东"),
            json.getJSONArray("transferStations").toStringList(),
        )
        assertEquals(
            listOf("南京南"),
            json.getJSONArray("mustPassStations").toStringList(),
        )
        assertEquals(420, json.getInt("earliestDeparture"))
        assertEquals(true, json.getBoolean("restrictTransfersToStations"))
        assertEquals(true, json.getBoolean("arrivalMustBeSameDay"))
        assertEquals(true, json.getBoolean("excludeNoHardSeat"))
        assertEquals(true, json.getBoolean("allowOvernightTransfer"))
    }

    @Test
    fun persistenceRoundTripKeepsEditableValues() {
        val parameters = SearchParameters(
            mode = SearchModeOption.Multi,
            maxTransfers = 1,
            minTransferMinutes = 40,
            resultLimit = 120,
            allowedTypes = "DK",
            bannedTrainNumbers = "K1",
            earliestDeparture = 300,
            latestDeparture = 900,
            includeSameCityAtOrigin = true,
            includeSameCityAtDestination = true,
            transferStations = "天津",
            mustPassStations = "济南",
            restrictTransfersToStations = true,
            excludeAllSoftSleeper = true,
        )

        val restored = SearchParameters.fromPersistenceJson(parameters.persistenceJson())

        assertEquals(parameters, restored)
    }

    @Test
    fun restoresDefaultsFromMalformedPersistence() {
        assertEquals(
            SearchParameters(),
            SearchParameters.fromPersistenceJson("not json"),
        )
    }

    @Test
    fun normalizesTypesAndDropsConflictingArrivalDays() {
        val restored = SearchParameters.fromPersistenceJson(
            JSONObject()
                .put("allowedTypes", "zyxG")
                .put("arrivalSameDay", true)
                .put("arrivalNextDay", true)
                .put("minTransferMinutes", 999)
                .toString(),
        )

        assertEquals("GZY", restored.allowedTypes)
        assertEquals(240, restored.minTransferMinutes)
        assertEquals(true, restored.arrivalSameDay)
        assertEquals(false, restored.arrivalNextDay)
    }

    @Test
    fun validatesTimeWindowsAndRestrictedTransfers() {
        assertNotNull(
            SearchParameters(earliestDeparture = 900, latestDeparture = 600)
                .validationError(),
        )
        assertNotNull(
            SearchParameters(restrictTransfersToStations = true)
                .validationError(),
        )
        assertNotNull(
            SearchParameters(allowedTypes = "")
                .validationError(),
        )
        assertNull(SearchParameters().validationError())
    }

    @Test
    fun clockHelpersRoundTripMinutes() {
        assertEquals("00:00", minutesToClock(0))
        assertEquals("07:05", minutesToClock(425))
        assertEquals(425, clockToMinutes("07:05"))
        assertNull(clockToMinutes("25:00"))
    }

    private fun JSONArray.toStringList(): List<String> =
        (0 until length()).map { getString(it) }
}
