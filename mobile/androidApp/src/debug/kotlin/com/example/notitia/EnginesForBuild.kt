package com.example.notitia

import com.example.notitia.ai.Engine
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.flowOf

// Without the gateway in local.properties, a debug build lends no engine, like a release build: the core hears with
// its own model, or the meetings wait for one.
fun enginesForBuild(): Flow<List<Engine>> =
    if (BuildConfig.GATEWAY_URL.isBlank() || BuildConfig.GATEWAY_KEY.isBlank()) {
        flowOf(emptyList())
    } else {
        flowOf(gatewayEngines(Gateway(BuildConfig.GATEWAY_URL, BuildConfig.GATEWAY_KEY)))
    }
