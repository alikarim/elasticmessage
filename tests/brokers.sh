#!/bin/sh
# Starts or removes the three real brokers used by the conformance run. Loopback only, no data kept.
case "$1" in
  up)
    set -e
    docker run -d --rm --name em-test-nats -p 127.0.0.1:14222:4222 nats:2.12-alpine -js >/dev/null
    docker run -d --rm --name em-test-rabbit -p 127.0.0.1:15672:5672 rabbitmq:4-alpine >/dev/null
    docker run -d --rm --name em-test-kafka -p 127.0.0.1:19092:19092 \
      -e KAFKA_NODE_ID=1 -e KAFKA_PROCESS_ROLES=broker,controller \
      -e KAFKA_LISTENERS=PLAINTEXT://0.0.0.0:19092,CONTROLLER://127.0.0.1:9093 \
      -e KAFKA_ADVERTISED_LISTENERS=PLAINTEXT://127.0.0.1:19092 \
      -e KAFKA_CONTROLLER_LISTENER_NAMES=CONTROLLER -e KAFKA_LISTENER_SECURITY_PROTOCOL_MAP=PLAINTEXT:PLAINTEXT,CONTROLLER:PLAINTEXT \
      -e KAFKA_CONTROLLER_QUORUM_VOTERS=1@127.0.0.1:9093 -e KAFKA_OFFSETS_TOPIC_REPLICATION_FACTOR=1 apache/kafka:3.9.1 >/dev/null
    for i in $(seq 90); do
      docker logs em-test-nats 2>&1 | grep -q 'Server is ready' && docker logs em-test-rabbit 2>&1 | grep -q 'startup complete' && docker logs em-test-kafka 2>&1 | grep -q 'Kafka Server started' && echo ready && exit 0
      sleep 1
    done; echo "not ready after 90 s"; exit 1 ;;
  down) docker rm -f em-test-nats em-test-rabbit em-test-kafka ;;
  *) echo "usage: $0 up|down"; exit 2 ;;
esac
