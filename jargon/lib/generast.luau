-- Generast AST constructors and traversal helpers matching orfevre::carte::GenerastNode JSON schema.

local generast = {}

local function normalize_children(children)
	if children == nil then
		return {}
	end
	return children
end

function generast.Text(str)
	return { type = "Text", text = tostring(str or "") }
end

function generast.Bold(children)
	return { type = "Bold", children = normalize_children(children) }
end

function generast.Italic(children)
	return { type = "Italic", children = normalize_children(children) }
end

function generast.Size(scale, children)
	return { type = "Size", scale = scale, children = normalize_children(children) }
end

function generast.TextColor(rgba, children)
	return { type = "TextColor", rgba = rgba, children = normalize_children(children) }
end

function generast.Ruby(ruby, children)
	return { type = "Ruby", ruby = tostring(ruby or ""), children = normalize_children(children) }
end

function generast.Boten(children)
	return { type = "Boten", children = normalize_children(children) }
end

function generast.Bosen(children)
	return { type = "Bosen", children = normalize_children(children) }
end

function generast.Indent(count, children)
	return { type = "Indent", count = count, children = normalize_children(children) }
end

function generast.LowFlying(count, children)
	return { type = "LowFlying", count = count, children = normalize_children(children) }
end

function generast.Wrap(count, children)
	return { type = "Wrap", count = count, children = normalize_children(children) }
end

function generast.Pill(rgba, children)
	return { type = "Pill", rgba = rgba, children = normalize_children(children) }
end

function generast.Freeze(children)
	return { type = "Freeze", children = normalize_children(children) }
end

local function is_node(v)
	return type(v) == "table" and v.type ~= nil
end

local function append_flattened(out, item)
	if item == nil then
		return
	end
	if is_node(item) then
		table.insert(out, item)
	elseif type(item) == "table" then
		for _, sub in ipairs(item) do
			append_flattened(out, sub)
		end
	end
end

-- Walk a GenerastNode or array of GenerastNodes, applying transform_text_fn(text, node)
-- to every Text node outside of Freeze subtrees.
-- transform_text_fn may return nil (keep unchanged), a single GenerastNode, or an array of GenerastNodes.
function generast.walk(node, transform_text_fn)
	if node == nil then
		return nil
	end

	if not is_node(node) then
		if type(node) ~= "table" then
			return node
		end
		local out = {}
		for _, child in ipairs(node) do
			append_flattened(out, generast.walk(child, transform_text_fn))
		end
		return out
	end

	if node.type == "Freeze" then
		return node
	end

	if node.type == "Text" then
		local res = transform_text_fn(node.text, node)
		if res == nil then
			return node
		end
		return res
	end

	local copy = {}
	for k, v in pairs(node) do
		if k ~= "children" then
			copy[k] = v
		end
	end
	local new_children = {}
	if type(node.children) == "table" then
		for _, child in ipairs(node.children) do
			append_flattened(new_children, generast.walk(child, transform_text_fn))
		end
	end
	copy.children = new_children
	return copy
end

function generast.to_plain_text(node)
	if node == nil then
		return ""
	end
	if not is_node(node) then
		if type(node) ~= "table" then
			return tostring(node)
		end
		local parts = {}
		for _, child in ipairs(node) do
			table.insert(parts, generast.to_plain_text(child))
		end
		return table.concat(parts)
	end
	if node.type == "Text" then
		return node.text or ""
	end
	local parts = {}
	if type(node.children) == "table" then
		for _, child in ipairs(node.children) do
			table.insert(parts, generast.to_plain_text(child))
		end
	end
	return table.concat(parts)
end

return generast
