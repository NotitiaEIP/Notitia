package com.example.notitia

import com.example.notitia.ai.Engine
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.flowOf

// A release build lends no engine: the core hears with its own model, offered with this empty list.
fun enginesForBuild(): Flow<List<Engine>> = flowOf(emptyList())
