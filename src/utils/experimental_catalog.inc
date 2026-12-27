// Included inside the i18n module's anonymous namespace.
nlohmann::json experimental_messages(std::string_view bytes,
                                     const nlohmann::json* dev) {
  auto messages = nlohmann::json::object();
  if (!bytes.empty()) {
    auto parsed =
        nlohmann::json::parse(bytes.begin(), bytes.end(), nullptr, false);
    if (parsed.is_object() && parsed["messages"].is_object()) {
      messages = std::move(parsed["messages"]);
    }
  }
  if (dev && dev->is_object()) {
    for (auto it = dev->begin(); it != dev->end(); ++it) {
      if (it->is_string() && it->get<std::string>() != "") {
        messages[it.key()] = *it;
      }
    }
  }
  return messages;
}
